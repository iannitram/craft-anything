//! A run's side of the project conversation: folding workflow events into the feed and keeping
//! it saved as the run goes. The feed itself (its items and file) is `engine::feed`.

pub use craft_anything_engine::feed::*;

use super::activity::{Activity, ActivityFile};
use super::*;

/// Fold one workflow event into the feed.
pub fn apply(feed: &mut Vec<FeedItem>, e: &RunEvent) {
    let end_stream = |feed: &mut Vec<FeedItem>| {
        if let Some(FeedItem::Agent { streaming, .. }) = feed.last_mut() {
            *streaming = false;
        }
    };
    match e {
        RunEvent::Step { step, text } => {
            end_stream(feed);
            feed.push(FeedItem::Step { step: *step, text: text.clone() });
        }
        RunEvent::Agent(AgentEvent::TextDelta { text }) => match feed.last_mut() {
            Some(FeedItem::Agent { text: t, streaming: true }) => t.push_str(text),
            _ => feed.push(FeedItem::Agent { text: text.clone(), streaming: true }),
        },
        // The builder's checklist: one list, updated in place.
        // Claude Code's TodoWrite, or our build_checklist (same shape) for API builders.
        RunEvent::Agent(AgentEvent::ToolStarted { tool, input, .. }) if tool == "TodoWrite" || tool == "build_checklist" => {
            if let Some(steps) = plan_from(input) {
                if feed.iter().any(|i| matches!(i, FeedItem::Plan(_))) && craft_anything_engine::feed::visible_plan(feed).is_none() {
                    // The person folded the last list (#504): a new list is a new card at the end,
                    // and the folded one goes.
                    feed.retain(|i| !matches!(i, FeedItem::Plan(_) | FeedItem::PlanDismissed));
                    feed.push(FeedItem::Plan(steps));
                } else {
                    match feed.iter_mut().find_map(|i| if let FeedItem::Plan(p) = i { Some(p) } else { None }) {
                        Some(p) => *p = steps,
                        None => feed.push(FeedItem::Plan(steps)),
                    }
                }
            }
        }
        RunEvent::Agent(AgentEvent::ToolStarted { tool, .. }) => {
            end_stream(feed);
            match feed.last_mut() {
                Some(FeedItem::Work { tools, .. }) => tools.push((tool.clone(), None)),
                _ => feed.push(FeedItem::Work { tools: vec![(tool.clone(), None)], notes: Vec::new() }),
            }
        }
        RunEvent::Agent(AgentEvent::ToolFinished { tool, ok, .. }) => {
            for item in feed.iter_mut().rev() {
                if let FeedItem::Work { tools, .. } = item
                    && let Some(slot) = tools.iter_mut().rev().find(|(t, done)| t == tool && done.is_none())
                {
                    slot.1 = Some(*ok);
                    break;
                }
            }
        }
        RunEvent::Agent(AgentEvent::Status { text }) => match feed.last_mut() {
            Some(FeedItem::Work { notes, .. }) => notes.push(text.clone()),
            _ => feed.push(FeedItem::Work { tools: Vec::new(), notes: vec![text.clone()] }),
        },
        // For the activity log; it doesn't interrupt what the builder is saying.
        RunEvent::Agent(AgentEvent::Output { .. }) => {}
        // For the raw stream only (#547).
        RunEvent::Agent(AgentEvent::Raw { .. }) => {}
        RunEvent::Agent(AgentEvent::Error { message, remediation, log }) => {
            end_stream(feed);
            feed.push(FeedItem::Error { message: message.clone(), remediation: remediation.clone(), log: log.clone() });
        }
        RunEvent::Agent(_) => end_stream(feed),
        RunEvent::Note { shown, pictures } => {
            end_stream(feed);
            feed.push(FeedItem::User(UserItem::new(shown.clone(), pictures.clone())));
        }
        RunEvent::Ask(r) => {
            // An answer worker may have persisted this request before the relay emits it.
            // Keep that row's answer and delivery identity instead of reviving the question.
            if !feed.iter().any(|item| matches!(item, FeedItem::Ask { request, .. } if request.id == r.id)) {
                feed.push(FeedItem::Ask { request: r.clone(), answer: None, submission: None });
            }
        }
        RunEvent::Checked(c) => feed.push(FeedItem::Check(c.clone())),
        RunEvent::Preview(_) => {}
        RunEvent::Finished { ok, message, paused } => {
            end_stream(feed);
            // #504: a run that ends with steps still open marks them stopped on the plan card,
            // instead of leaving them "Doing"; a later run's checklist updates the list again.
            if let Some(FeedItem::Plan(steps)) = feed.iter_mut().rev().find(|i| matches!(i, FeedItem::Plan(_))) {
                for step in steps {
                    if step.status == PlanStatus::Doing {
                        step.status = PlanStatus::Stopped;
                    }
                }
            }
            // An agent error already explains itself; don't say it twice.
            let explained = matches!(feed.last(), Some(FeedItem::Error { .. }));
            if *paused {
                feed.push(FeedItem::Paused);
            } else if !ok && !explained {
                feed.push(FeedItem::Error { message: message.clone(), remediation: None, log: None });
            }
        }
    }
}

/// The steps of a TodoWrite call (`{todos: [{content, activeForm, status}]}`).
pub fn plan_from(input: &Value) -> Option<Vec<PlanStep>> {
    input
        .get("todos")?
        .as_array()?
        .iter()
        .map(|t| {
            let text = t.get("content")?.as_str()?.to_string();
            let doing = t.get("activeForm").and_then(Value::as_str).unwrap_or(&text).to_string();
            let status = match t.get("status")?.as_str()? {
                "completed" => PlanStatus::Done,
                "in_progress" => PlanStatus::Doing,
                _ => PlanStatus::Todo,
            };
            Some(PlanStep { text, doing, status })
        })
        .collect()
}

/// A run's feed: every event goes in, and it's saved at most every couple of seconds while it
/// changes and at once when the run ends.
pub(super) struct FeedLog {
    root: PathBuf,
    feed: LoadedFeed,
    saved_at: Option<std::time::Instant>,
    activity: Arc<Activity>,
    log: ActivityFile,
}

impl FeedLog {
    pub(super) fn open(ws: &Workspace) -> FeedLog {
        let activity = Arc::new(Activity::new(vec![ws.app_dir(), ws.root.clone()]));
        FeedLog { root: ws.root.clone(), feed: load_for_write(ws), saved_at: None, activity, log: ActivityFile::new(&ws.root) }
    }

    pub(super) fn activity(&self) -> Arc<Activity> {
        self.activity.clone()
    }

    pub(super) fn record(&mut self, e: &RunEvent) {
        let lines = self.activity.record(e);
        self.log.append(&lines, &self.activity);
        apply(&mut self.feed, e);
        self.save(matches!(e, RunEvent::Finished { .. }));
    }

    pub(super) fn items(&self) -> &[FeedItem] {
        &self.feed
    }

    pub(super) fn push(&mut self, item: FeedItem) {
        self.feed.push(item);
        self.save(true);
    }

    pub(super) fn persist_submission(&mut self, request: &craft_anything_engine::inbox::Request, shown: &str, submission: &str) -> Result<(), ToolError> {
        self.persist_submission_using(request, shown, submission, save)
    }

    fn persist_submission_using(
        &mut self,
        request: &craft_anything_engine::inbox::Request,
        shown: &str,
        submission: &str,
        persist: impl FnOnce(&std::path::Path, &mut LoadedFeed) -> Result<(), ToolError>,
    ) -> Result<(), ToolError> {
        let mut candidate = self.feed.clone();
        if !candidate.iter().any(|item| matches!(item, FeedItem::Ask { request: current, .. } if current.id == request.id)) {
            candidate.push(FeedItem::Ask { request: request.clone(), answer: None, submission: None });
        }
        submitted(&mut candidate, &request.id, shown, submission);
        if let Err(error) = persist(&self.root, &mut candidate) {
            // Replacement can succeed before its directory sync fails. Refresh only replies
            // actually present on disk, preserving this run's unsaved events and read guard.
            // A pre-write failure must not turn the attempted reply into saved history.
            if let Ok(ws) = Workspace::open(&self.root) {
                for saved in load(&ws) {
                    let FeedItem::Ask { request, submission: Some(_), .. } = &saved else { continue };
                    if let Some(local) = self.feed.iter_mut().find(|item| matches!(item, FeedItem::Ask { request: local, .. } if local.id == request.id)) {
                        *local = saved;
                    } else {
                        self.feed.push(saved);
                    }
                }
            }
            return Err(error);
        }
        self.feed = candidate;
        self.saved_at = Some(std::time::Instant::now());
        Ok(())
    }

    fn save(&mut self, now: bool) {
        if !now && self.saved_at.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
            return;
        }
        // Answers given elsewhere while it runs (the CLI, an agent's project_inbox_answer) went
        // into the file; keep them.
        if let Ok(ws) = Workspace::open(&self.root) {
            for item in load(&ws) {
                if let FeedItem::Ask { request, answer: Some(a), submission: None } = item {
                    answered(&mut self.feed, &request.id, &a);
                }
            }
        }
        if let Err(e) = save(&self.root, &mut self.feed) {
            log::warn!("couldn't save the project's feed: {}", e.message);
            if !self.feed.iter().any(|item| matches!(item, FeedItem::Error { message, .. } if message == &e.message)) {
                // Keep the latest run event last: a persistence notice does not explain a
                // later build failure, which `apply(Finished)` must still report.
                self.feed.insert(0, FeedItem::Error { message: e.message, remediation: e.remediation, log: None });
            }
        }
        self.saved_at = Some(std::time::Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_ask_keeps_the_saved_reply_without_an_unanswered_copy() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "x", "Keep my reply", TargetRef::None).unwrap();
        let inbox = Inbox::new(ws.inbox_dir());
        let mut log = FeedLog::open(&ws);
        let id = inbox.post(craft_anything_engine::inbox::RequestKind::Question, "Which colour?", "", vec![], true, None).unwrap();
        let relayed = inbox.pending().into_iter().find(|request| request.id == id).unwrap();
        let submission = inbox
            .answer_with(&id, &Answer { text: Some("Blue".into()), ..Default::default() }, "Blue", |request, submission| {
                log.persist_submission(request, "Blue", submission)
            })
            .unwrap();

        log.record(&RunEvent::Ask(relayed));
        let rows: Vec<_> = log.items().iter().filter(|item| matches!(item, FeedItem::Ask { request, .. } if request.id == id)).collect();
        assert_eq!(rows.len(), 1, "a delayed relay must not revive an already answered request");
        assert!(matches!(rows[0], FeedItem::Ask { answer: Some(shown), submission: Some(saved), .. } if shown == "Blue" && saved == &submission));
        let mut displayed = log.items().to_vec();
        project_deliveries(&ws.root, &mut displayed);
        assert!(!displayed.iter().any(|item| matches!(item, FeedItem::Ask { request, answer: None, .. } if request.id == id)));

        let next = inbox.post(craft_anything_engine::inbox::RequestKind::Question, "Which shape?", "", vec![], true, None).unwrap();
        let relayed = inbox.pending().into_iter().find(|request| request.id == next).unwrap();
        log.record(&RunEvent::Ask(relayed.clone()));
        log.record(&RunEvent::Ask(relayed));
        assert_eq!(
            log.items().iter().filter(|item| matches!(item, FeedItem::Ask { request, answer: None, submission: None } if request.id == next)).count(),
            1
        );
    }

    #[test]
    fn a_failed_live_reply_save_does_not_become_an_in_memory_submission() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "x", "Keep my reply", TargetRef::None).unwrap();
        let inbox = Inbox::new(ws.inbox_dir());
        let id = inbox.post(craft_anything_engine::inbox::RequestKind::Question, "Which colour?", "", vec![], true, None).unwrap();
        let mut log = FeedLog::open(&ws);
        let before = log.items().to_vec();
        std::fs::create_dir(ws.root.join(FEED_FILE)).unwrap();
        let result = inbox.answer_with(&id, &Answer { text: Some("Blue".into()), ..Default::default() }, "Blue", |request, submission| {
            log.persist_submission(request, "Blue", submission)
        });
        assert!(result.is_err());
        assert_eq!(log.items(), before.as_slice());
        assert!(log.items().iter().any(|item| matches!(item, FeedItem::Ask { request, answer: None, submission: None } if request.id == id)));
        assert!(!ws.inbox_dir().join(format!("{id}.answer.json")).exists());
        let mut displayed = log.items().to_vec();
        project_deliveries(&ws.root, &mut displayed);
        assert!(!displayed.iter().any(|item| matches!(item, FeedItem::Error { message, .. } if message.contains("is saved"))));
    }

    #[test]
    fn a_reply_replaced_before_a_sync_error_stays_visible_but_unconfirmed() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "x", "Keep my reply", TargetRef::None).unwrap();
        let inbox = Inbox::new(ws.inbox_dir());
        let id = inbox.post(craft_anything_engine::inbox::RequestKind::Question, "Which colour?", "", vec![], true, None).unwrap();
        let mut log = FeedLog::open(&ws);
        let event = RunEvent::Agent(AgentEvent::TextDelta { text: "Still building.".into() });
        apply(&mut log.feed, &event);
        let answer = Answer { text: Some("Blue".into()), ..Default::default() };
        let result = inbox.answer_with(&id, &answer, "Blue", |request, submission| {
            log.persist_submission_using(request, "Blue", submission, |root, candidate| {
                save(root, candidate)?;
                Err(ToolError::new(ErrorCode::FileError, "Sync after replacement failed."))
            })
        });
        assert_eq!(result.unwrap_err().message, "Sync after replacement failed.");
        let saved_reply = load(&ws).into_iter().find(|item| matches!(item, FeedItem::Ask { request, .. } if request.id == id)).unwrap();
        assert!(log.items().contains(&saved_reply), "a completed replacement stays visible after its sync error");
        assert!(matches!(&saved_reply, FeedItem::Ask { answer: Some(shown), submission: Some(_), .. } if shown == "Blue"));
        assert!(log.items().iter().any(|item| matches!(item, FeedItem::Agent { text, streaming: true } if text == "Still building.")));
        assert!(!ws.inbox_dir().join(format!("{id}.answer.json")).exists(), "the failed save still prevents publication");
        let mut displayed = log.items().to_vec();
        project_deliveries(&ws.root, &mut displayed);
        assert!(displayed.iter().any(|item| matches!(item, FeedItem::Ask { request, answer: None, .. } if request.id == id)));
        assert!(displayed.iter().any(|item| matches!(item, FeedItem::Error { message, .. } if message.contains("Blue") && message.contains("is saved"))));

        let submission = inbox.answer_with(&id, &answer, "Blue", |request, submission| log.persist_submission(request, "Blue", submission)).unwrap();
        assert!(for_display(&ws).iter().any(|item| matches!(item, FeedItem::Ask { request, answer: Some(shown), submission: Some(saved) }
            if request.id == id && shown == "Blue" && saved == &submission)));
        assert_eq!(log.items().iter().filter(|item| matches!(item, FeedItem::Ask { request, .. } if request.id == id)).count(), 1);
    }

    #[test]
    fn delivery_guidance_does_not_hide_a_later_build_failure() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "x", "Keep my reply", TargetRef::None).unwrap();
        let inbox = Inbox::new(ws.inbox_dir());
        let id = inbox.post(craft_anything_engine::inbox::RequestKind::Question, "Which colour?", "", vec![], true, None).unwrap();
        std::fs::create_dir(ws.inbox_dir().join(format!("{id}.answer.json"))).unwrap();
        assert!(inbox.answer_recorded(&ws, &id, &Answer { text: Some("Blue".into()), ..Default::default() }, "Blue").is_err());
        let mut displayed = for_display(&ws);
        apply(&mut displayed, &RunEvent::Finished { ok: false, message: "The builder failed separately".into(), paused: false });
        assert!(matches!(displayed.last(), Some(FeedItem::Error { message, .. }) if message == "The builder failed separately"));
        assert!(displayed.iter().any(|item| matches!(item, FeedItem::Error { message, .. } if message.contains("Blue"))));
    }

    #[test]
    fn a_run_cannot_overwrite_a_feed_it_failed_to_load() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "x", "Fallback", TargetRef::None).unwrap();
        let path = ws.root.join(FEED_FILE);
        std::fs::create_dir(&path).unwrap();
        let mut log = FeedLog::open(&ws);
        std::fs::remove_dir(&path).unwrap();
        let repaired = br#"[{"User":"Recovered elsewhere"}]"#;
        std::fs::write(&path, repaired).unwrap();
        log.push(FeedItem::Paused);
        log.record(&RunEvent::Finished { ok: false, message: "A separate build failure".into(), paused: false });
        assert_eq!(std::fs::read(&path).unwrap(), repaired);
        assert!(log.items().iter().any(|item| matches!(item, FeedItem::Paused)));
        assert!(log.items().iter().any(|item| matches!(item, FeedItem::Error { remediation: Some(_), .. })), "the read failure keeps its recovery guidance");
        assert!(
            matches!(log.items().last(), Some(FeedItem::Error { message, .. }) if message == "A separate build failure"),
            "a save notice does not explain the build's failure"
        );
    }

    #[test]
    fn every_event_counts_as_activity() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "x", "y", TargetRef::None).unwrap();
        let mut log = FeedLog::open(&ws);
        let activity = log.activity();
        // Well apart: recording saves files, which takes a while on a busy machine.
        std::thread::sleep(Duration::from_millis(1500));
        assert!(activity.quiet_for() >= Duration::from_millis(1500));
        log.record(&RunEvent::Step { step: Step::Study, text: "Looking".into() });
        assert!(activity.quiet_for() < Duration::from_millis(1500));
    }

    #[test]
    fn the_builders_checklist_is_one_list_updated_in_place() {
        let todo = |status: &str| {
            json!({"todos": [
                {"content": "Lay out the arena", "activeForm": "Laying out the arena", "status": "completed"},
                {"content": "Add the snake", "activeForm": "Adding the snake", "status": status},
            ]})
        };
        let call = |status: &str| RunEvent::Agent(AgentEvent::ToolStarted { call_id: "t".into(), tool: "TodoWrite".into(), input: todo(status) });
        let mut feed = vec![FeedItem::User(UserItem::Text("A snake game".into()))];
        apply(&mut feed, &call("in_progress"));
        apply(&mut feed, &RunEvent::Agent(AgentEvent::TextDelta { text: "Working.".into() }));
        apply(&mut feed, &call("completed"));
        let plans: Vec<_> = feed.iter().filter_map(|f| if let FeedItem::Plan(p) = f { Some(p) } else { None }).collect();
        assert_eq!(plans.len(), 1, "one checklist, updated in place");
        assert_eq!(plans[0][0].doing, "Laying out the arena");
        assert!(plans[0].iter().all(|s| s.status == PlanStatus::Done));
        assert!(!feed.iter().any(|f| matches!(f, FeedItem::Work { .. })), "the checklist isn't tool work");
        assert!(plan_from(&json!({"todos": "nope"})).is_none());
        // An API builder's build_checklist is the same list.
        let mut feed2 = Vec::new();
        apply(&mut feed2, &RunEvent::Agent(AgentEvent::ToolStarted { call_id: "c".into(), tool: "build_checklist".into(), input: todo("in_progress") }));
        assert!(matches!(feed2.as_slice(), [FeedItem::Plan(p)] if p.len() == 2));
    }

    /// #504: a folded checklist doesn't come back by being updated; the next one a run writes is
    /// a new card at the end, and there's only ever one checklist in the feed.
    #[test]
    fn a_folded_checklist_gives_way_to_the_next_one() {
        let todo = |status: &str| json!({"todos": [{"content": "Lay out the arena", "activeForm": "Laying out the arena", "status": status}]});
        let call = |status: &str| RunEvent::Agent(AgentEvent::ToolStarted { call_id: "t".into(), tool: "TodoWrite".into(), input: todo(status) });
        let plans = |f: &[FeedItem]| f.iter().filter(|i| matches!(i, FeedItem::Plan(_))).count();
        let mut feed = vec![FeedItem::User(UserItem::Text("A game".into()))];
        apply(&mut feed, &call("in_progress"));
        apply(&mut feed, &call("completed"));
        assert_eq!(plans(&feed), 1, "updates in place while the list isn't folded");
        assert!(craft_anything_engine::feed::dismiss_plan(&mut feed), "the list folds");
        assert!(craft_anything_engine::feed::visible_plan(&feed).is_none());
        apply(&mut feed, &call("in_progress"));
        assert_eq!(plans(&feed), 1, "one checklist, not one folded and one new");
        assert!(!feed.iter().any(|i| matches!(i, FeedItem::PlanDismissed)), "the fold went with the old list");
        assert!(craft_anything_engine::feed::visible_plan(&feed).is_some(), "the new list shows");
        assert!(matches!(feed.last(), Some(FeedItem::Plan(p)) if p[0].status == PlanStatus::Doing));
    }

    /// #504: a run that ends with steps still open marks them stopped on the plan card instead of
    /// leaving them "Doing"; a paused run stops them too, and the next run's checklist takes over.
    #[test]
    fn a_run_that_ends_marks_open_steps_stopped() {
        let todo = |status: &str| {
            json!({"todos": [
                {"content": "Lay out the arena", "activeForm": "Laying out the arena", "status": "completed"},
                {"content": "Add the snake", "activeForm": "Adding the snake", "status": status},
                {"content": "Keep score", "activeForm": "Keeping score", "status": "pending"},
            ]})
        };
        let call = |status: &str| RunEvent::Agent(AgentEvent::ToolStarted { call_id: "t".into(), tool: "TodoWrite".into(), input: todo(status) });
        let steps = |f: &[FeedItem]| craft_anything_engine::feed::visible_plan(f).unwrap().to_vec();
        let mut feed = vec![FeedItem::User(UserItem::Text("A snake game".into()))];
        apply(&mut feed, &call("in_progress"));
        apply(&mut feed, &RunEvent::Finished { ok: true, message: "Ready.".into(), paused: false });
        let after = steps(&feed);
        assert_eq!(after[0].status, PlanStatus::Done, "done steps stay done");
        assert_eq!(after[1].status, PlanStatus::Stopped, "the step left open stops");
        assert_eq!(after[2].status, PlanStatus::Todo, "never-started steps stay as they were");
        // A paused run stops the open step too, and the next run's checklist takes the list over.
        let mut paused = vec![FeedItem::User(UserItem::Text("A snake game".into()))];
        apply(&mut paused, &call("in_progress"));
        apply(&mut paused, &RunEvent::Finished { ok: true, message: "Paused.".into(), paused: true });
        assert!(steps(&paused).iter().any(|s| s.status == PlanStatus::Stopped), "pausing stops the open step too");
        apply(&mut paused, &call("in_progress"));
        assert!(steps(&paused).iter().any(|s| s.status == PlanStatus::Doing), "the next run's checklist takes over");
        // No checklist: nothing to mark, nothing to lose.
        let mut bare = vec![FeedItem::User(UserItem::Text("A game".into()))];
        apply(&mut bare, &RunEvent::Finished { ok: true, message: "Ready.".into(), paused: false });
        assert!(matches!(bare.last(), Some(FeedItem::User(_))));
    }

    #[test]
    fn a_run_keeps_the_feed_in_the_project() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "x", "Clone it", TargetRef::None).unwrap();
        let mut log = FeedLog::open(&ws);
        log.push(FeedItem::User(UserItem::Text("Make it blue".into())));
        log.record(&RunEvent::Agent(AgentEvent::TextDelta { text: "Done.".into() }));
        log.record(&RunEvent::Finished { ok: true, message: "Ready.".into(), paused: false });
        assert!(matches!(load(&ws).as_slice(), [FeedItem::User(a), FeedItem::User(b), FeedItem::Agent { text, streaming: false }]
            if a.text() == "Clone it" && b.text() == "Make it blue" && text == "Done."));
        // An answer written to the file by someone else while it runs survives the run's saves.
        let inbox = Inbox::new(ws.inbox_dir());
        let id = inbox.post(craft_anything_engine::inbox::RequestKind::Question, "Blue?", "", vec![], true, None).unwrap();
        let q = inbox.pending().into_iter().find(|r| r.id == id).unwrap();
        log.record(&RunEvent::Ask(q.clone()));
        record_answer(&ws, &q, "Yes").unwrap();
        log.record(&RunEvent::Finished { ok: true, message: "Ready.".into(), paused: false });
        assert!(load(&ws).iter().any(|i| matches!(i, FeedItem::Ask { answer: Some(a), .. } if a == "Yes")));
    }
}
