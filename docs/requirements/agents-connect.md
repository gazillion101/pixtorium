# Connecting an agent

Status: **done** (product owner, 2026-10-09: "not just claude code, right?
Also the Claude app. And don't forget the ChatGPT/Codex"). ChatGPT is
reachable only through a public address (AC-6), left for a separate
decision. Outside the formal spec
(no layer rules change); unit and e2e tests.

The desktop editor serves its tools over MCP at a local address
(`http://127.0.0.1:PORT/mcp`, Agents › Let AI agents edit). Until now the
Agents menu offered only "Copy Claude Code command". Each agent connects
differently (checked 2026-10-09):

| Agent | How it reaches a local MCP server |
|---|---|
| Claude Code | HTTP: `claude mcp add --transport http NAME URL` |
| Codex (CLI, IDE extension, desktop app; one shared `~/.codex/config.toml`) | HTTP: `codex mcp add NAME --url URL` |
| Claude Desktop (the Claude app) | stdio only: `claude_desktop_config.json`, `mcpServers` with `command` and `args`; no URL |
| ChatGPT (web and app) | public HTTPS only (developer mode, paid plans); not `127.0.0.1` |

## Requirements

- **AC-1** The Agents menu has a **Connect** section with one entry per
  agent: Claude Code, Codex, Claude Desktop, ChatGPT.
- **AC-2 Claude Code**: **Copy command** copies
  `claude mcp add -s user --transport http pixtorium URL`: for the
  person (user scope), so it works in every project, not only the folder
  where the command was run (Claude Code's default scope).
- **AC-3 Codex**: **Copy command** copies
  `codex mcp add pixtorium --url URL`; the hover text says it serves the
  CLI, the IDE extension and the app alike.
- **AC-4 Bridge**: `pixtorium-mcp --connect URL` relays MCP between stdio
  and the editor's address: each message read from stdin is posted to URL
  and the answer written to stdout; notifications (no answer) write
  nothing. If the editor is not running or agents are off, each request
  gets an MCP error saying "Pixtorium is not running, or Agents › Let AI
  agents edit is off". Without `--connect`, `pixtorium-mcp` is the
  headless engine, as now.
- **AC-5 Claude Desktop**: **Add to Claude Desktop** writes a `pixtorium`
  entry (`command`: the absolute path of `pixtorium-mcp` beside the
  editor, `args`: `["--connect", URL]`) into Claude Desktop's
  `claude_desktop_config.json` (macOS `~/Library/Application
  Support/Claude/`, Windows `%APPDATA%\Claude\`, Linux
  `~/.config/Claude/`), keeping every other setting and server, and says
  "Restart Claude Desktop to connect". A file that is not valid JSON is
  left untouched (the editor says so). **Copy settings** copies the same
  entry as JSON for doing it by hand. If `pixtorium-mcp` is not beside the
  editor, both say so instead.
- **AC-6 ChatGPT**: shown, not offered: "ChatGPT connects only to servers
  on the internet, not to this computer." Exposing the editor (which can
  open and save files) on a public address is out of scope until decided
  separately.
- **AC-7** Every command and entry uses the current address (the port in
  use).
- **AC-8** Acceptance: unit tests for the config merge (adds, replaces an
  older `pixtorium` entry, keeps the rest, refuses invalid JSON, creates a
  missing file) and for the bridge against a live editor (an initialize
  and a tools/list round-trip; a clear error when nothing listens).
- **AC-9** The endpoint answers what it cannot take with an error, not
  silence: a message that is not a JSON object (`null`, a batch, a bare
  value) gets `-32600 invalid request`; `new_image` with a width or height
  below 1 says "width and height must be at least 1" (it had quietly made a
  1 pixel image). Found probing the endpoint with malformed requests.
- **AC-10** Every line gets an answer and the server keeps serving: a line
  that is not UTF-8 gets `-32700 parse error` (it had ended the stdio
  server); a message whose `jsonrpc` is not `"2.0"`, or whose id is neither
  a string nor a whole number (a fraction, or one too large to give back
  exactly), gets `-32600 invalid request`.

## More tools for agents (issue #515)

Asked on GitHub and Reddit by agent builders (2026-10-28). The editor does
things the tools cannot yet: text layers, the Export dialog's watermark and
"Fit for" targets, moving a layer. Each is added as a tool or option that
mirrors the editor's behavior, with every parameter in the tool's schema.

- **AC-11 Watermark on an export.** `save_image` takes `watermark`: an
  object with `text` (required, not empty), `corner` (bottom-right,
  bottom-left, top-right, top-left, center; default bottom-right),
  `size_percent` (1 to 40, default 4), `opacity` (1 to 100, default 70) and
  `dark` (default false). The copy carries it as the Export dialog's
  watermark does (UX-296): after the scaling and sharpening, the picture
  itself unchanged. It does not read or change the watermark set in the
  app's settings. It is refused with a clear message for an `.ora` file
  (that keeps the layers, not a copy), for an empty `text`, an unknown key
  or corner, or a number out of range.

- **AC-12 Fit for a target on an export.** `save_image` takes `fit_for`: one
  of `portrait_post` (1080 x 1350), `square_post` (1080 x 1080), `story`
  (1080 x 1920), `thumbnail` (1280 x 720), `link_preview` (1200 x 630) and
  `pin` (1000 x 1500), the targets of the Crop tool's "Fit for" (UX-295).
  The copy is the biggest centered part of the picture with the target's
  proportions, scaled up or down to exactly its size, then sharpened and
  watermarked as the other options say. The picture itself is unchanged. It
  is refused with `long_side` (the target gives the size), for an `.ora`
  file, and for a name that is not in the list. The names stay in step with
  the Crop tool's targets (a test compares them). The other #515 items
  already exist: the `layer` tool's `add_text`, `set_text`, `move` and
  `transform` actions, and `image_info`, which lists the History.
