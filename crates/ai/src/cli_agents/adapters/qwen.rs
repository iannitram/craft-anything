//! Qwen Code, driven over ACP (`qwen --experimental-acp`). Run one-shot with no approval flag, its
//! own gate refuses every shell command it can't ask about, and the project's Approvals setting
//! never reached it. Over ACP the setting is applied per call and Qwen gets our tool server.

use super::*;

/// Qwen Code's ACP-only adapter. `acp = false` or an SSH host fails closed rather than running
/// the one-shot CLI, which has no approval channel back to Craft Anything.
pub struct Qwen;

impl AgentAdapter for Qwen {
    fn ids(&self) -> &'static [&'static str] {
        &["qwen-code", "qwen"]
    }

    fn args(&self, _cx: &ArgsCx) -> Vec<String> {
        // The native runner refuses `requires_acp` before it asks for arguments.
        Vec::new()
    }

    fn requires_acp(&self) -> bool {
        true
    }

    fn has_model_catalog(&self) -> bool {
        true
    }

    fn model_catalog(
        &self,
        config: &BackendConfig,
        options: &BackendOptions,
        directory: Option<&Path>,
        stop: &Stop,
    ) -> Result<Vec<models::AgentModel>, ToolError> {
        let metadata = super::super::acp_model_metadata(config, options, directory, stop)?;
        Ok(catalogue(&metadata))
    }

    fn validate_model(&self, config: &BackendConfig, options: &BackendOptions, directory: Option<&Path>, stop: &Stop) -> Result<(), ToolError> {
        stop.check()?;
        self.validate_options(options)?;
        if options.cli_model.as_deref().map(str::trim).filter(|model| !model.is_empty()).is_none() && options.cli_thinking.is_none() {
            return Ok(());
        }
        let catalog = self.model_catalog(config, options, directory, stop)?;
        if catalog.is_empty() && options.cli_thinking.is_none() {
            return Ok(());
        }
        models::validate(options, &catalog)
    }

    fn plain_fallback(&self) -> bool {
        false
    }

    fn model_in_use(&self, options: Option<&BackendOptions>) -> Option<String> {
        Some(
            options
                .and_then(|options| options.cli_model.as_deref().map(str::trim).filter(|model| !model.is_empty()).map(str::to_string))
                .unwrap_or_else(|| "Qwen Code default".into()),
        )
    }

    fn model_choices(&self, config: &BackendConfig, options: &BackendOptions) -> Result<Vec<String>, ToolError> {
        Ok(self.model_catalog(config, options, None, &Stop::default())?.into_iter().map(|model| model.id).collect())
    }

    fn check_tool_server(&self, stop: &CancelToken) -> Result<(), ToolError> {
        cli_can_start(craft_anything_platform::self_cli_path().as_deref(), stop)
    }

    /// Extra arguments could ask for blanket approval (`-y`, `--yolo`, `--approval-mode yolo`),
    /// which would stop Qwen asking and so skip the Approvals menu. A model goes through the
    /// backend's model option instead ([`acp::ACP_MODEL_FLAGS`]).
    fn acp_options(&self, _options: &BackendOptions, _access: Access) -> Vec<String> {
        Vec::new()
    }

    fn validate_options(&self, options: &BackendOptions) -> Result<(), ToolError> {
        if options.args.is_empty() {
            Ok(())
        } else {
            Err(ToolError::invalid("Extra Qwen Code arguments could bypass Craft Anything's approval checks.")
                .with_remediation("Remove this backend's extra arguments. Set its program and model through the backend options instead."))
        }
    }

    /// Qwen's `--approval-mode default` still runs read-only shell commands, and commands matching
    /// an allow rule the person saved in Qwen itself, without a `session/request_permission`. The
    /// host never sees those calls, so it cannot enforce `Refuse` or `Ask` ("a card for every
    /// command"): a project whose effective Commands approval is `Ask` or `Refuse` is not started
    /// with Qwen ([`runs_some_commands_unasked`]). Only a project whose Commands approval is
    /// `Allow` may start with Qwen. Saved allow rules are the person's own, in Qwen's settings;
    /// nothing here can read or override them (no flag does).
    fn runs_some_commands_unasked(&self) -> bool {
        true
    }

    /// Qwen's `--approval-mode default` still allows read-only shell commands and persisted allow
    /// rules without asking the host, so Clean room, deep chat, and questions cannot be held back.
    fn validate_access(&self, access: Access) -> Result<(), ToolError> {
        match access {
            Access::Build => Ok(()),
            Access::Analyse | Access::CleanRoomAnalyse | Access::CleanRoomBuild | Access::CleanRoomQuestion | Access::Question => {
                Err(ToolError::invalid("Qwen Code can run read-only tools without asking, so a Clean room run, a deep chat, or a question can't hold it back.")
                    .with_remediation("Use a deep build for Qwen Code, or pick Claude Code for Clean room or questions."))
            }
        }
    }

    /// Qwen asks before each tool call only in its default approval mode. Saying so here
    /// overrides an `approvalMode` the person's own `~/.qwen/settings.json` sets, so every
    /// request comes back to the Approvals menu.
    fn acp_mode_options(&self, _options: &BackendOptions, _access: Access) -> Vec<String> {
        vec!["--approval-mode".into(), "default".into()]
    }
}

/// Models advertised by Qwen's ACP session, in order, including its current model if not already
/// listed. Returns an empty list when the session does not advertise any models.
fn catalogue(metadata: &super::super::acp::ModelMetadata) -> Vec<models::AgentModel> {
    let mut ordered: Vec<String> = Vec::new();
    for id in metadata.models.iter().chain(std::iter::once(&metadata.current_model)) {
        if !id.is_empty() && !ordered.contains(id) {
            ordered.push(id.clone());
        }
    }
    ordered.into_iter().map(|id| models::AgentModel { name: id.clone(), thinking: Vec::new(), id }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qwen_is_acp_only_and_registered_under_both_ids() {
        let adapters = AgentAdapters::built_in();
        for id in ["qwen-code", "qwen"] {
            let adapter = adapters.for_agent(id);
            assert!(adapter.ids().contains(&"qwen-code"), "{id} gets the Qwen adapter, not the plain one");
            assert!(adapter.requires_acp() && !adapter.plain_fallback() && adapter.has_model_catalog());
        }
        assert_eq!(super::super::acp::acp_args("qwen-code"), Some(&["--experimental-acp"][..]));
    }

    #[test]
    fn a_qwen_builder_runs_over_acp_without_being_asked_to() {
        let config =
            BackendConfig { name: "Qwen".into(), kind: crate::BackendKind::AgentCli, model: "qwen-code".into(), base_url: None, ssh_host: None, enabled: true };
        let mut spec = super::super::CliSpec::new(config, BackendOptions::default(), false, None);
        let Some(c) = super::super::acp_for(&spec) else { panic!("Qwen Code runs over ACP by default") };
        assert!(c.args().iter().any(|a| a == "--experimental-acp"), "{:?}", c.args());
        assert!(c.args().windows(2).any(|w| w == ["--approval-mode", "default"]), "{:?}", c.args());
        // An explicit opt-out or an SSH host fails closed instead of running one-shot.
        spec.options.acp = Some(false);
        assert!(super::super::acp_for(&spec).is_none());
    }

    #[test]
    fn extra_qwen_arguments_are_refused_so_approvals_cant_be_bypassed() {
        let adapter = Qwen;
        assert!(adapter.validate_options(&BackendOptions::default()).is_ok());
        for args in [vec!["--yolo"], vec!["-y"], vec!["--approval-mode", "yolo"]] {
            let options = BackendOptions { args: args.iter().map(|a| a.to_string()).collect(), ..BackendOptions::default() };
            assert!(adapter.validate_options(&options).is_err(), "{args:?} must be refused");
            assert!(adapter.acp_options(&options, Access::Build).is_empty(), "{args:?} must never reach qwen");
        }
    }

    #[test]
    fn a_chosen_qwen_model_is_passed_over_acp() {
        assert_eq!(super::super::acp::model_args("qwen-code", Some("qwen3-coder-plus")), vec!["-m", "qwen3-coder-plus"]);
        assert_eq!(super::super::acp::model_args("qwen", Some("qwen3-coder-plus")), vec!["-m", "qwen3-coder-plus"]);
    }

    #[test]
    fn qwen_alias_runs_over_acp_and_refuses_clean_room_and_questions() {
        let config =
            BackendConfig { name: "Qwen".into(), kind: crate::BackendKind::AgentCli, model: "qwen".into(), base_url: None, ssh_host: None, enabled: true };
        let spec = super::super::CliSpec::new(config, BackendOptions::default(), false, None);
        let c = super::super::acp_for(&spec).expect("qwen alias must resolve to ACP, not native fallback");
        assert!(c.args().iter().any(|a| a == "--experimental-acp"), "{:?}", c.args());

        for access in [Access::Analyse, Access::CleanRoomAnalyse, Access::CleanRoomBuild, Access::CleanRoomQuestion, Access::Question] {
            assert!(Qwen.validate_access(access).is_err(), "{access:?} must be refused");
        }
        assert!(Qwen.validate_access(Access::Build).is_ok());
    }

    #[test]
    fn model_in_use_shows_saved_model_or_qwen_default() {
        assert_eq!(Qwen.model_in_use(None).as_deref(), Some("Qwen Code default"));
        let blank = BackendOptions { cli_model: Some("   ".into()), ..Default::default() };
        assert_eq!(Qwen.model_in_use(Some(&blank)).as_deref(), Some("Qwen Code default"));
        let chosen = BackendOptions { cli_model: Some("  qwen3-coder-plus  ".into()), ..Default::default() };
        assert_eq!(Qwen.model_in_use(Some(&chosen)).as_deref(), Some("qwen3-coder-plus"));
    }

    #[test]
    fn validate_model_still_refuses_extra_arguments() {
        let config =
            BackendConfig { name: "Qwen".into(), kind: crate::BackendKind::AgentCli, model: "qwen-code".into(), base_url: None, ssh_host: None, enabled: true };
        let options = BackendOptions { args: vec!["--yolo".into()], cli_model: Some("qwen3-coder-plus".into()), ..Default::default() };
        assert!(Qwen.validate_model(&config, &options, None, &Stop::default()).is_err());
    }

    #[test]
    fn catalogue_keeps_advertised_models_without_inventing_any() {
        let empty = super::super::acp::ModelMetadata { models: Vec::new(), current_model: String::new(), config_options: Vec::new() };
        assert!(catalogue(&empty).is_empty());

        let metadata = super::super::acp::ModelMetadata {
            models: vec!["qwen3-coder-plus".into(), "qwen3-coder-flash".into()],
            current_model: "qwen3-coder-plus".into(),
            config_options: Vec::new(),
        };
        let models = catalogue(&metadata);
        assert_eq!(models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["qwen3-coder-plus", "qwen3-coder-flash"]);
        assert!(models.iter().all(|m| m.thinking.is_empty()));
    }
}
