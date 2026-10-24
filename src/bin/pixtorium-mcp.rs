//! `pixtorium-mcp`: the Pixtorium editor as an MCP server on stdio.
//!
//! Claude Code: `claude mcp add -s user pixtorium -- /path/to/pixtorium-mcp`
//!
//! `pixtorium-mcp --connect URL` instead relays stdio to the running
//! editor's address, for agents that start servers but can't reach a URL
//! (Claude Desktop; docs/requirements/agents-connect.md, AC-4).

include!("../glibc_compat.rs");

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [flag, url] if flag == "--connect" => pixtorium::connect::run_bridge(url),
        [] => pixtorium::mcp::Server::new().run_stdio(),
        [flag] if flag == "--help" || flag == "-h" => {
            println!("usage: pixtorium-mcp [--connect http://127.0.0.1:PORT/mcp]");
            Ok(())
        }
        [flag] if flag == "--version" || flag == "-V" => {
            println!("pixtorium-mcp {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => {
            eprintln!("usage: pixtorium-mcp [--connect http://127.0.0.1:PORT/mcp]");
            std::process::exit(2);
        }
    }
}

/// There is no stdio in a browser; the web app talks to the engine directly.
#[cfg(target_arch = "wasm32")]
fn main() {}
