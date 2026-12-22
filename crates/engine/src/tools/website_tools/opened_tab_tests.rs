//! The private browser's capture reads the tab `web_site_open` loaded the site in, and refuses a
//! page of the browser's own (#3151). Against a stand-in DevTools endpoint on 127.0.0.1 that plays
//! the private browser: no real browser is started.

use super::own_browser_tests::{read_request, ws_read, ws_write};
use super::{ShownPage, SiteBrowser, browsers_own_page};
use crate::tools::web_common::{self, Browser};
use craft_anything_engines::cdp;
use craft_anything_platform::sync::Mutex;
use serde_json::{Value, json};
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// The stand-in browser's tabs, in the order it lists them, and the tabs each connection was to.
#[derive(Default)]
struct Tabs {
    listed: Vec<(String, String)>,
    connected: Vec<String>,
    /// Where an address redirects to, as a site sending example.test to www.example.test does.
    redirect: Option<(String, String)>,
    /// Reading a page's facts fails, as when a page stops answering after it has moved.
    facts_fail: bool,
    /// A DevTools method the tab refuses, as a tab that stops answering before it moves does.
    refuse: Option<String>,
    /// A script error the next page throws while it loads.
    load_error: Option<String>,
}

impl Tabs {
    fn url_of(&self, id: &str) -> String {
        self.listed.iter().find(|(t, _)| t == id).map(|(_, u)| u.clone()).unwrap_or_default()
    }
}

/// A private browser with one blank tab, already in the engine's session as `web_site_open`
/// leaves it.
fn private_browser() -> (crate::Engine, Arc<Mutex<Tabs>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let tabs = Arc::new(Mutex::new(Tabs { listed: vec![("TAB1".into(), "about:blank".into())], ..Tabs::default() }));
    let shared = tabs.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let tabs = shared.clone();
            std::thread::spawn(move || serve(stream, port, &tabs));
        }
    });
    let mut s = crate::testing::session();
    s.settings.engines.tools.chromium = Some(std::env::current_exe().unwrap());
    let e = crate::Engine::new(s);
    let ep = cdp::parse_endpoint(&format!("http://127.0.0.1:{port}")).unwrap();
    e.session().ext.insert(Arc::new(SiteBrowser {
        _owner: Mutex::new(Browser::attached(&ep, "Edg/150", "1.3")),
        endpoint: ep,
        product: "Edg/150".into(),
        version: "1.3".into(),
        shown: Mutex::new(ShownPage::default()),
        signed_in: None,
        sign_in_revision: None,
        own_tab: None,
        tab_closed: AtomicBool::new(false),
    }));
    (e, tabs)
}

fn serve(mut stream: TcpStream, port: u16, tabs: &Mutex<Tabs>) {
    let (path, key) = read_request(&mut stream);
    let ws = |p: &str| format!("ws://127.0.0.1:{port}{p}");
    let body = match path.as_str() {
        "/json/version" => json!({"Browser": "Edg/150", "Protocol-Version": "1.3", "webSocketDebuggerUrl": ws("/devtools/browser/B")}),
        "/json/list" => {
            let t = tabs.lock().unwrap();
            json!(
                t.listed
                    .iter()
                    .map(|(id, url)| json!({"id": id, "type": "page", "url": url, "webSocketDebuggerUrl": ws(&format!("/devtools/page/{id}"))}))
                    .collect::<Vec<_>>()
            )
        }
        _ => {
            let (Some(key), Some(tab)) = (key, path.strip_prefix("/devtools/page/").map(str::to_string)) else { return };
            let accept = crate::tools::browser_tools::tests::ws_accept(&key);
            let _ = write!(stream, "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n");
            tabs.lock().unwrap().connected.push(tab.clone());
            serve_page(&mut stream, &tab, tabs);
            return;
        }
    };
    let body = body.to_string();
    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
}

/// One tab's connection: a navigation changes its address, scripts read it, screenshots are a
/// small white picture.
fn serve_page(stream: &mut TcpStream, tab: &str, tabs: &Mutex<Tabs>) {
    let png = web_common::encode_png(&web_common::Image { width: 4, height: 4, rgba: vec![255; 64] }).unwrap();
    while let Some(msg) = ws_read(stream) {
        let Ok(req) = serde_json::from_str::<Value>(&msg) else { continue };
        let method = req["method"].as_str().unwrap_or_default();
        if tabs.lock().unwrap().refuse.as_deref() == Some(method) {
            ws_write(stream, &json!({"id": req["id"], "error": {"code": -32000, "message": "the tab stopped answering"}}).to_string());
            continue;
        }
        let result = match method {
            "Page.navigate" => {
                let mut t = tabs.lock().unwrap();
                let asked = req["params"]["url"].as_str().unwrap_or_default().to_string();
                let to = t.redirect.clone().filter(|(from, _)| *from == asked).map_or(asked, |(_, to)| to);
                if let Some(row) = t.listed.iter_mut().find(|(id, _)| id == tab) {
                    row.1 = to;
                }
                json!({"frameId": "F"})
            }
            "Runtime.evaluate" => {
                let (url, facts_fail) = {
                    let t = tabs.lock().unwrap();
                    (t.url_of(tab), t.facts_fail)
                };
                let expr = req["params"]["expression"].as_str().unwrap_or_default();
                if facts_fail && expr != "location.href" {
                    ws_write(stream, &json!({"id": req["id"], "error": {"code": -32000, "message": "the page stopped answering"}}).to_string());
                    continue;
                }
                let value = if expr == "location.href" {
                    json!(url)
                } else if expr.starts_with("Math.max(") {
                    json!(900)
                } else {
                    json!({"url": url, "title": "Site", "width": 1440, "height": 900})
                };
                json!({"result": {"value": value}})
            }
            "Page.captureScreenshot" => json!({"data": web_common::b64_encode(&png)}),
            _ => json!({}),
        };
        ws_write(stream, &json!({"id": req["id"], "result": result}).to_string());
        if method == "Page.navigate" {
            if let Some(text) = tabs.lock().unwrap().load_error.take() {
                ws_write(stream, &json!({"method": "Runtime.exceptionThrown", "params": {"exceptionDetails": {"text": text}}}).to_string());
            }
            ws_write(stream, &json!({"method": "Page.loadEventFired", "params": {}}).to_string());
        }
    }
}

fn call(e: &crate::Engine, id: &str, p: Value) -> Result<Value, craft_anything_evidence::ToolError> {
    e.call(id, p, crate::CallOptions::new(crate::Caller::Mcp).with_consent(crate::Consent::Granted)).map(|o| o.to_json())
}

fn open(e: &crate::Engine, url: &str) {
    call(e, "web_site_open", json!({"url": url, "settle_ms": 0, "timeout_secs": 20})).unwrap();
}

fn capture(e: &crate::Engine, out: &std::path::Path) -> Result<Value, craft_anything_evidence::ToolError> {
    call(e, "web_site_capture", json!({"output_directory": out.display().to_string(), "widths": [1440], "timeout_secs": 30}))
}

/// The browser lists its own new-tab page before the site's tab once the site has opened, as Edge
/// did on Windows: the capture still photographs the tab the site was opened in.
#[test]
fn a_new_tab_page_listed_first_is_not_what_is_captured() {
    let (e, tabs) = private_browser();
    open(&e, "https://site.test/");
    tabs.lock().unwrap().listed.insert(0, ("NTP".into(), "edge://newtab/".into()));
    let dir = tempfile::tempdir().unwrap();
    let out = capture(&e, &dir.path().join("capture")).unwrap();
    assert!(out.to_string().contains("Captured https://site.test/"), "{out}");
    let t = tabs.lock().unwrap();
    assert!(!t.connected.contains(&"NTP".to_string()), "the new-tab page was read: {:?}", t.connected);
}

/// A tab that shows a page of the browser's own, internal or loaded from the web, is refused with
/// words that say so, and nothing is written.
#[test]
fn a_page_of_the_browsers_own_is_refused() {
    for own in ["edge://newtab/", "chrome://new-tab-page/", "https://ntp.msn.com/edge/ntp?locale=en-gb"] {
        let (e, tabs) = private_browser();
        open(&e, "https://site.test/");
        tabs.lock().unwrap().listed[0].1 = own.into();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("capture");
        let err = capture(&e, &out).unwrap_err();
        assert!(err.message.contains("a page of its own") && err.message.contains("instead of the website"), "{own}: {err:?}");
        assert!(err.remediation.is_some_and(|r| r.starts_with("Try again")), "{own}");
        assert!(!out.exists(), "{own}: a folder was made for a capture that didn't happen");
    }
}

/// A site that redirects to another host is the site: it is captured.
#[test]
fn a_redirected_site_is_still_captured() {
    let (e, tabs) = private_browser();
    tabs.lock().unwrap().redirect = Some(("https://example.test/".into(), "https://www.example.test/en/".into()));
    open(&e, "https://example.test/");
    let dir = tempfile::tempdir().unwrap();
    let out = capture(&e, &dir.path().join("capture")).unwrap();
    assert!(out.to_string().contains("Captured https://www.example.test/en/"), "{out}");
}

/// A site that lands on a web new-tab page wasn't asked for one: that page is refused, not
/// captured as the site.
#[test]
fn a_site_that_lands_on_a_new_tab_page_is_refused() {
    let (e, tabs) = private_browser();
    tabs.lock().unwrap().redirect = Some(("https://site.test/".into(), "https://ntp.msn.com/edge/ntp".into()));
    open(&e, "https://site.test/");
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("capture");
    let err = capture(&e, &out).unwrap_err();
    assert!(err.message.contains("a page of its own"), "{err:?}");
    assert!(!out.exists(), "a folder was made for a capture that didn't happen");
}

/// An open that fails after its tab has moved is judged by the address it tried, not the one
/// opened before: a web new-tab page opened on purpose earlier doesn't let the browser's
/// new-tab page through when the next site lands there.
#[test]
fn a_failed_open_is_judged_by_the_address_it_tried() {
    let (e, tabs) = private_browser();
    open(&e, "https://ntp.msn.com/edge/ntp");
    {
        let mut t = tabs.lock().unwrap();
        t.redirect = Some(("https://site.test/".into(), "https://ntp.msn.com/edge/ntp".into()));
        t.facts_fail = true;
    }
    assert!(call(&e, "web_site_open", json!({"url": "https://site.test/", "settle_ms": 0, "timeout_secs": 20})).is_err());
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("capture");
    let err = capture(&e, &out).unwrap_err();
    assert!(err.message.contains("a page of its own"), "{err:?}");
    assert!(!out.exists(), "a folder was made for a capture that didn't happen");
}

/// An open that fails before its tab moves leaves the tab as it was, and the tools after it
/// judge that page as before: a web new-tab page opened on purpose is still captured.
#[test]
fn an_open_that_fails_before_the_tab_moves_changes_nothing() {
    let (e, tabs) = private_browser();
    open(&e, "https://ntp.msn.com/edge/ntp");
    tabs.lock().unwrap().refuse = Some("Emulation.setDeviceMetricsOverride".into());
    assert!(call(&e, "web_site_open", json!({"url": "https://site.test/", "settle_ms": 0, "timeout_secs": 20})).is_err());
    tabs.lock().unwrap().refuse = None;
    let dir = tempfile::tempdir().unwrap();
    let out = capture(&e, &dir.path().join("capture")).unwrap();
    assert!(out.to_string().contains("Captured https://ntp.msn.com/edge/ntp"), "{out}");
}

/// An open that fails after its tab moved leaves no health from the page before it: the capture
/// of the new page doesn't report the old page's errors, nor says it loaded without any.
#[test]
fn a_failed_open_leaves_no_health_from_the_page_before() {
    let (e, tabs) = private_browser();
    tabs.lock().unwrap().load_error = Some("Boom on the first page".into());
    open(&e, "https://first.test/");
    tabs.lock().unwrap().facts_fail = true;
    assert!(call(&e, "web_site_open", json!({"url": "https://second.test/", "settle_ms": 0, "timeout_secs": 20})).is_err());
    tabs.lock().unwrap().facts_fail = false;
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("capture");
    capture(&e, &out).unwrap();
    let recorded = std::fs::read_to_string(out.join("capture.json")).unwrap();
    assert!(recorded.contains("second.test") && !recorded.contains("Boom on the first page"), "{recorded}");
    let readme = std::fs::read_to_string(out.join("README.md")).unwrap();
    assert!(!readme.contains("Boom on the first page") && !readme.contains("loaded without script errors"), "{readme}");
}

/// When the tab the site was opened in has closed, the states capture refuses without leaving its
/// folder behind, so the same call works once the site is open again.
#[test]
fn a_refused_states_capture_can_be_retried_with_the_same_folder() {
    let (e, tabs) = private_browser();
    open(&e, "https://site.test/");
    tabs.lock().unwrap().listed = vec![("TAB2".into(), "edge://newtab/".into())];
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("states");
    let states = |e: &crate::Engine| call(e, "web_page_states_capture", json!({"output_directory": out.display().to_string(), "timeout_secs": 30}));
    let err = states(&e).unwrap_err();
    assert!(err.message.contains("has closed"), "{err:?}");
    assert!(!out.exists(), "the refused call left its folder behind");
    open(&e, "https://site.test/");
    states(&e).unwrap();
    assert!(out.is_dir());
}

/// Browser schemes and web new-tab pages are the browser's; a site on another host than the one
/// asked for is not, and a web new-tab page someone opened on purpose is what they asked for.
#[test]
fn which_pages_are_the_browsers_own() {
    for own in ["edge://newtab/", "chrome://newtab/", "about:newtab", "chrome-search://local-ntp/local-ntp.html", "vivaldi://startpage", "brave://newtab"] {
        assert!(browsers_own_page(own, "https://example.com/"), "{own}");
    }
    assert!(browsers_own_page("https://www.google.com/_/chrome/newtab?ie=UTF-8", "https://example.com/"));
    for site in ["https://www.example.com/", "https://example.co.uk/", "https://login.example.net/sign-in?next=/", "https://www.google.com/search?q=x"] {
        assert!(!browsers_own_page(site, "https://example.com/"), "{site}");
    }
    assert!(!browsers_own_page("https://ntp.msn.com/edge/ntp?x=1", "https://ntp.msn.com/edge/ntp"));
}

/// A web new-tab page opened on purpose at a plain address is that page: with the default port
/// written as such, in capitals, with a final dot or slash; on another port it is not.
#[test]
fn a_new_tab_page_opened_on_purpose_at_a_plain_address_is_known() {
    let here = "https://ntp.msn.com/edge/ntp?locale=en-gb";
    for asked in ["https://ntp.msn.com:443/edge/ntp", "HTTPS://NTP.MSN.COM/edge/ntp", "https://ntp.msn.com./edge/ntp/"] {
        assert!(!browsers_own_page(here, asked), "{asked}");
    }
    assert!(browsers_own_page(here, "https://ntp.msn.com:8443/edge/ntp"));
}

/// The exemption fails closed: an address that isn't written plainly is not taken for the
/// new-tab page, whatever it may lead to, so the page the tab shows is refused. A backslash or a
/// sign-in part can hide another host the browser goes to; another spelling of the port or an
/// escaped host is refused on purpose rather than read by a URL parser.
#[test]
fn an_oddly_written_new_tab_address_is_not_exempt() {
    let here = "https://ntp.msn.com/edge/ntp";
    for asked in [
        "https://example.test\\@ntp.msn.com/edge/ntp",
        "https://someone@ntp.msn.com/edge/ntp",
        "https://ntp.msn.com:00443/edge/ntp",
        "https://ntp%2emsn.com/edge/ntp",
    ] {
        assert!(browsers_own_page(here, asked), "{asked}");
    }
}

/// The person who opened the new-tab page at an odd address is told how to get it captured.
#[test]
fn a_refused_odd_new_tab_address_says_to_use_the_plain_one() {
    let (e, tabs) = private_browser();
    tabs.lock().unwrap().redirect = Some(("https://ntp.msn.com:00443/edge/ntp".into(), "https://ntp.msn.com/edge/ntp".into()));
    open(&e, "https://ntp.msn.com:00443/edge/ntp");
    let dir = tempfile::tempdir().unwrap();
    let err = capture(&e, &dir.path().join("capture")).unwrap_err();
    assert!(err.message.contains("a page of its own"), "{err:?}");
    assert!(err.remediation.is_some_and(|r| r.contains("plain address")), "the refusal says what to do");
}
