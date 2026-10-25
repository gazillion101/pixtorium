//! Connecting agents to the running editor
//! (docs/requirements/agents-connect.md): the commands each agent needs,
//! the stdio bridge for Claude Desktop (AC-4) and the entry written into
//! its settings (AC-5).

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// The server's name as agents list it.
pub const NAME: &str = "pixtorium";

const NOT_RUNNING: &str = "Pixtorium is not running, or Agents › Let AI agents edit is off";

/// AC-2.
pub fn claude_code_command(url: &str) -> String {
    format!("claude mcp add -s user --transport http {NAME} {url}")
}

/// AC-3.
pub fn codex_command(url: &str) -> String {
    format!("codex mcp add {NAME} --url {url}")
}

/// Relays one message to the editor at `url`; the answer, if the message
/// wants one (AC-4).
pub fn relay(agent: &ureq::Agent, url: &str, line: &str) -> Option<String> {
    let id = serde_json::from_str::<Value>(line)
        .ok()
        .and_then(|v| v.get("id").cloned());
    let answer = agent
        .post(url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .send(line)
        .ok()
        .and_then(|mut r| {
            let ok = r.status().is_success();
            let text = r.body_mut().read_to_string().ok()?;
            ok.then_some(text)
        });
    match (answer, id) {
        (Some(text), _) if !text.trim().is_empty() => Some(text.trim().to_string()),
        // A notification: nothing to say.
        (_, None) => None,
        (Some(_), Some(_)) => None,
        (None, Some(id)) => Some(
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32000, "message": NOT_RUNNING },
            })
            .to_string(),
        ),
    }
}

/// `pixtorium-mcp --connect URL`: stdio on one side, the editor on the
/// other.
pub fn run_bridge(url: &str) -> io::Result<()> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(std::time::Duration::from_secs(3)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut out = io::stdout().lock();
    let mut input = io::stdin().lock();
    let mut buf = Vec::new();
    while let Some(line) = crate::mcp::read_message(&mut input, &mut buf)? {
        let reply = match line {
            Ok(line) if line.trim().is_empty() => continue,
            Ok(line) => relay(&agent, url, line),
            Err(()) => Some(crate::mcp::not_utf8()),
        };
        if let Some(reply) = reply {
            writeln!(out, "{reply}")?;
            out.flush()?;
        }
    }
    Ok(())
}

/// `pixtorium-mcp` beside the running editor, if it is there.
pub fn bridge_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let p = exe.with_file_name(format!("pixtorium-mcp{}", std::env::consts::EXE_SUFFIX));
    p.is_file().then_some(p)
}

/// Claude Desktop's settings file (AC-5).
pub fn claude_desktop_config() -> Option<PathBuf> {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let dir = if cfg!(target_os = "windows") {
        env("APPDATA")?.join("Claude")
    } else if cfg!(target_os = "macos") {
        env("HOME")?.join("Library/Application Support/Claude")
    } else {
        env("XDG_CONFIG_HOME")
            .or_else(|| env("HOME").map(|h| h.join(".config")))?
            .join("Claude")
    };
    Some(dir.join("claude_desktop_config.json"))
}

/// The `mcpServers` entry that starts the bridge.
pub fn claude_desktop_entry(bridge: &Path, url: &str) -> Value {
    json!({
        "command": bridge.display().to_string(),
        "args": ["--connect", url],
    })
}

/// The entry as a settings snippet, for adding by hand.
pub fn claude_desktop_snippet(bridge: &Path, url: &str) -> String {
    let v = json!({ "mcpServers": { NAME: claude_desktop_entry(bridge, url) } });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// Claude Desktop's settings with our entry added or replaced, everything
/// else kept; `None` for a missing file.
pub fn merge_claude_desktop(text: Option<&str>, entry: Value) -> Result<String, String> {
    let mut v: Value = match text {
        Some(t) if !t.trim().is_empty() => serde_json::from_str(t).map_err(|e| {
            crate::i18n::en_args(
                "Claude Desktop's settings are not valid JSON ({e})",
                &[("e", &e)],
            )
        })?,
        _ => json!({}),
    };
    let root = v
        .as_object_mut()
        .ok_or("Claude Desktop's settings are not a JSON object")?;
    let servers = root.entry("mcpServers").or_insert_with(|| json!({}));
    let servers = servers
        .as_object_mut()
        .ok_or("Claude Desktop's mcpServers is not a JSON object")?;
    servers.insert(NAME.to_string(), entry);
    serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
}

/// Writes our entry into the settings at `path`; an existing file is kept
/// beside it as `.bak` first.
pub fn add_to_claude_desktop(path: &Path, bridge: &Path, url: &str) -> Result<(), String> {
    let old = match std::fs::read_to_string(path) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => {
            return Err(crate::i18n::en_args(
                "Can't read {path}: {e}",
                &[("path", &path.display()), ("e", &e)],
            ));
        }
    };
    let new = merge_claude_desktop(old.as_deref(), claude_desktop_entry(bridge, url))?;
    let fail = |e: io::Error| {
        crate::i18n::en_args(
            "Can't write {path}: {e}",
            &[("path", &path.display()), ("e", &e)],
        )
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    if let Some(old) = &old {
        std::fs::write(path.with_extension("json.bak"), old).map_err(fail)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, new + "\n").map_err(fail)?;
    std::fs::rename(&tmp, path).map_err(fail)
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "http://127.0.0.1:8765/mcp";

    fn entry() -> Value {
        claude_desktop_entry(Path::new("/opt/pixtorium/pixtorium-mcp"), URL)
    }

    #[test]
    fn commands_name_the_address() {
        assert_eq!(
            claude_code_command(URL),
            "claude mcp add -s user --transport http pixtorium http://127.0.0.1:8765/mcp"
        );
        assert_eq!(
            codex_command(URL),
            "codex mcp add pixtorium --url http://127.0.0.1:8765/mcp"
        );
    }

    #[test]
    fn merge_adds_replaces_and_keeps_the_rest() {
        // A missing file.
        let v: Value = serde_json::from_str(&merge_claude_desktop(None, entry()).unwrap()).unwrap();
        assert_eq!(
            v["mcpServers"]["pixtorium"]["args"],
            json!(["--connect", URL])
        );
        // Other settings and servers stay; an older entry is replaced.
        let old = r#"{"globalShortcut": "Ctrl+Space",
            "mcpServers": {"files": {"command": "fs-mcp"},
                           "pixtorium": {"command": "/old/path"}}}"#;
        let v: Value =
            serde_json::from_str(&merge_claude_desktop(Some(old), entry()).unwrap()).unwrap();
        assert_eq!(v["globalShortcut"], "Ctrl+Space");
        assert_eq!(v["mcpServers"]["files"]["command"], "fs-mcp");
        assert_eq!(
            v["mcpServers"]["pixtorium"]["command"],
            "/opt/pixtorium/pixtorium-mcp"
        );
        // Not JSON, or not an object: refused.
        assert!(merge_claude_desktop(Some("{oops"), entry()).is_err());
        assert!(merge_claude_desktop(Some("[1]"), entry()).is_err());
        assert!(merge_claude_desktop(Some(r#"{"mcpServers": 3}"#), entry()).is_err());
    }

    #[test]
    fn adding_writes_the_file_and_keeps_a_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Claude").join("claude_desktop_config.json");
        let bridge = Path::new("/opt/pixtorium/pixtorium-mcp");
        add_to_claude_desktop(&path, bridge, URL).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["pixtorium"]["args"][1], URL);
        add_to_claude_desktop(&path, bridge, URL).unwrap();
        assert!(path.with_extension("json.bak").is_file());
        // Invalid settings are left as they are.
        std::fs::write(&path, "{oops").unwrap();
        assert!(add_to_claude_desktop(&path, bridge, URL).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{oops");
    }

    #[test]
    fn the_bridge_says_when_nothing_listens() {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(std::time::Duration::from_secs(1)))
            .build()
            .into();
        // A port nothing listens on: bind one, then free it.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let url = format!("http://127.0.0.1:{port}/mcp");
        let reply = relay(
            &agent,
            &url,
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/list"}"#,
        )
        .expect("a request gets an answer");
        let v: Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(v["id"], 7);
        assert!(
            v["error"]["message"]
                .as_str()
                .unwrap()
                .contains("not running")
        );
        // A notification gets none.
        assert_eq!(
            relay(
                &agent,
                &url,
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
            ),
            None
        );
    }
}
