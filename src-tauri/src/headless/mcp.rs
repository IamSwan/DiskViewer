//! The MCP server: one JSON-RPC message per line over stdio.
//!
//! Serves the stateless revision, where each request names its version in `_meta`,
//! and the older ones that open with `initialize`.

use std::collections::HashSet;
use std::io::{self, BufRead, Write};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use super::query;
use crate::engine::Engine;

const STATELESS: &str = "2026-07-28";
/// The versions with a handshake, newest first.
const HANDSHAKE: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
/// The longest one call waits for a scan: under 20 s once the answer is sent.
const WAIT: Duration = Duration::from_millis(19_800);

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const UNSUPPORTED_VERSION: i64 = -32022;

fn failure(id: Option<&Value>, code: i64, message: &str) -> Value {
    let mut reply = json!({"jsonrpc": "2.0", "error": {"code": code, "message": message}});
    if let Some(id) = id {
        reply["id"] = id.clone();
    }
    reply
}

fn send(output: &Mutex<impl Write>, message: &Value) {
    let mut output = output.lock().unwrap();
    // A client that stopped reading is noticed when stdin closes.
    let _ = writeln!(output, "{message}").and_then(|()| output.flush());
}

/// Serves until `input` ends. Calls still waiting then are left unanswered.
pub fn serve(
    engine: Arc<Engine>,
    input: impl BufRead,
    output: Arc<Mutex<impl Write + Send + 'static>>,
) -> io::Result<()> {
    // Ids of the calls being worked on; a cancelled one is taken out.
    let pending = Arc::new(Mutex::new(HashSet::new()));
    for line in input.split(b'\n') {
        let line = line?;
        let line = String::from_utf8_lossy(&line);
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.is_empty() {
            continue;
        }
        let message: Value = match serde_json::from_str(line) {
            Ok(message) => message,
            Err(error) => {
                let why = format!("Parse error: {error}");
                send(&output, &failure(None, PARSE_ERROR, &why));
                continue;
            }
        };
        if message["method"] == "notifications/cancelled" {
            let id = message["params"]["requestId"].to_string();
            pending.lock().unwrap().remove(&id);
        } else if message["method"] == "tools/call" && message.get("id").is_some() {
            // A call can wait for a scan: on its own thread, so that others go ahead.
            let id = message["id"].to_string();
            pending.lock().unwrap().insert(id.clone());
            let (engine, output, pending) = (engine.clone(), output.clone(), pending.clone());
            thread::spawn(move || {
                let reply = handle(&engine, &message);
                if pending.lock().unwrap().remove(&id)
                    && let Some(reply) = reply
                {
                    send(&output, &reply);
                }
            });
        } else if let Some(reply) = handle(&engine, &message) {
            send(&output, &reply);
        }
    }
    Ok(())
}

/// The reply to one message, if it wants one.
fn handle(engine: &Arc<Engine>, message: &Value) -> Option<Value> {
    let id = message.get("id");
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        // A response: no request is ever sent, so there is nothing to do with it.
        if message.get("result").is_some() || message.get("error").is_some() {
            return None;
        }
        return Some(failure(id, INVALID_REQUEST, "Not a JSON-RPC request."));
    };
    // Without an id it is a notification.
    let id = id?;
    if !(id.is_string() || id.is_number()) {
        let why = "The id must be a string or a number.";
        return Some(failure(None, INVALID_REQUEST, why));
    }
    Some(match answer(engine, method, &message["params"]) {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err((code, why)) if code == UNSUPPORTED_VERSION => {
            let mut reply = failure(Some(id), code, &why);
            reply["error"]["data"] = json!({
                "supported": versions(),
                "requested": message["params"]["_meta"][VERSION_KEY],
            });
            reply
        }
        Err((code, why)) => failure(Some(id), code, &why),
    })
}

fn versions() -> Vec<&'static str> {
    [STATELESS].into_iter().chain(HANDSHAKE).collect()
}

fn server() -> Value {
    json!({"name": "disk-viewer", "title": "Disk Viewer", "version": env!("CARGO_PKG_VERSION")})
}

fn answer(engine: &Arc<Engine>, method: &str, params: &Value) -> Result<Value, (i64, String)> {
    let version = &params["_meta"][VERSION_KEY];
    let stateless = !version.is_null();
    if stateless {
        if version != STATELESS {
            return Err((UNSUPPORTED_VERSION, "Unsupported protocol version".into()));
        }
        if !params["_meta"][CAPABILITIES_KEY].is_object() {
            let why = format!("`_meta` is missing {CAPABILITIES_KEY}.");
            return Err((INVALID_PARAMS, why));
        }
    }
    let mut result = match method {
        "initialize" if !stateless => {
            let asked = params["protocolVersion"].as_str();
            let version = HANDSHAKE.iter().find(|&&known| Some(known) == asked);
            json!({
                "protocolVersion": version.unwrap_or(&HANDSHAKE[0]),
                "capabilities": {"tools": {}},
                "serverInfo": server(),
            })
        }
        "ping" if !stateless => json!({}),
        "server/discover" if stateless => {
            json!({"supportedVersions": versions(), "capabilities": {"tools": {}}})
        }
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => call(engine, params, stateless)?,
        _ => return Err((METHOD_NOT_FOUND, format!("Method not found: {method}"))),
    };
    if stateless {
        result["resultType"] = "complete".into();
        result["_meta"] = json!({"io.modelcontextprotocol/serverInfo": server()});
        if method != "tools/call" {
            result["ttlMs"] = 3_600_000.into();
            result["cacheScope"] = "public".into();
        }
    }
    Ok(result)
}

fn tools() -> Value {
    let annotations = json!({"readOnlyHint": true, "openWorldHint": false});
    json!([
        {
            "name": "list_disks",
            "title": "List disks",
            "description": "Lists this Windows computer's disks: name, path, whether \
                connected, total and free bytes (1 GB = 1024^3 bytes, as in File \
                Explorer), and scannedAt, the date in Unix milliseconds of the saved \
                scan of its folders (null if there is none). Never starts a scan. Give \
                a disk's path to open_folder.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "annotations": annotations,
        },
        {
            "name": "open_folder",
            "title": "Show what takes the space in a folder",
            "description": "Lists a folder's files and subfolders, largest first, with \
                the bytes each takes on disk (1 GB = 1024^3 bytes, as in File \
                Explorer). To find what fills a disk, start at its path from \
                list_disks and go down into the largest folder. `total` is what is \
                used at this level. `rest` counts and sums the entries not listed; \
                small ones are grouped there and can't be opened. `unread` is the \
                number of folders that couldn't be read. `missing` (top level only) is \
                used space the scan couldn't account for. `complete: false` means the \
                disk is still being scanned: the sizes are still growing, or are those \
                of the previous scan; call again without refresh for the rest. \
                `scannedAt` (Unix milliseconds) is when the sizes were measured, null \
                during a first scan. A saved scan answers at once, however old.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "A full folder path such as C:\\Users, or a \
                            disk's path from list_disks. Case doesn't matter.",
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": query::MOST_ROWS,
                        "default": query::DEFAULT_ROWS,
                        "description": "Rows to list; the others are added to rest.",
                    },
                    "refresh": {
                        "type": "boolean",
                        "default": false,
                        "description": "Scan the whole disk again first. It can take \
                            a while: use only when freshness matters.",
                    },
                },
                "required": ["path"],
                "additionalProperties": false,
            },
            "annotations": annotations,
        },
    ])
}

fn call(engine: &Arc<Engine>, params: &Value, stateless: bool) -> Result<Value, (i64, String)> {
    let invalid = |why: String| (INVALID_PARAMS, why);
    let name = params["name"]
        .as_str()
        .ok_or_else(|| invalid("A tool call needs a name.".into()))?;
    let none = Map::new();
    let arguments = match &params["arguments"] {
        Value::Null => &none,
        Value::Object(arguments) => arguments,
        _ => return Err(invalid("The arguments must be an object.".into())),
    };
    let outcome = match name {
        "list_disks" => list_disks(engine, arguments),
        "open_folder" => open_folder(engine, arguments),
        _ => return Err(invalid(format!("Unknown tool: {name}"))),
    };
    Ok(match outcome {
        Ok(value) => {
            let text = json!([{"type": "text", "text": value.to_string()}]);
            let mut result = json!({"content": text, "isError": false});
            // Before the stateless revision, structured content had to be an object.
            if stateless || value.is_object() {
                result["structuredContent"] = value;
            }
            result
        }
        // In the result, not a protocol error, so that the model reads it and retries.
        Err(why) => json!({"content": [{"type": "text", "text": why}], "isError": true}),
    })
}

fn only(arguments: &Map<String, Value>, known: &[&str]) -> Result<(), String> {
    match arguments.keys().find(|key| !known.contains(&key.as_str())) {
        Some(key) => Err(format!("Unknown argument `{key}`.")),
        None => Ok(()),
    }
}

fn list_disks(engine: &Arc<Engine>, arguments: &Map<String, Value>) -> Result<Value, String> {
    only(arguments, &[])?;
    serde_json::to_value(query::disks(engine)).map_err(|e| e.to_string())
}

fn open_folder(engine: &Arc<Engine>, arguments: &Map<String, Value>) -> Result<Value, String> {
    let deadline = Instant::now() + WAIT;
    only(arguments, &["path", "limit", "refresh"])?;
    // Models often send null for an argument they leave out.
    let given = |name| arguments.get(name).filter(|value| !value.is_null());
    let path = given("path")
        .and_then(Value::as_str)
        .ok_or("`path` is required: a folder such as C:\\Users, or a disk's path.")?;
    let rows = match given("limit") {
        None => query::DEFAULT_ROWS,
        Some(limit) => limit
            .as_u64()
            .filter(|rows| (1..=query::MOST_ROWS as u64).contains(rows))
            .ok_or("`limit` must be a whole number from 1 to 100.")?
            as usize,
    };
    let refresh = match given("refresh") {
        None => false,
        Some(refresh) => refresh
            .as_bool()
            .ok_or("`refresh` must be true or false.")?,
    };
    let report = query::folder(engine, path, rows, refresh, Some(deadline))?;
    serde_json::to_value(report).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::query::tests::engine as engine_on;
    use crate::test_dir::TestDir;

    /// The replies to these lines. Tool calls go through `handle` instead: `serve`
    /// answers them on threads of their own.
    fn served(engine: Arc<Engine>, lines: &[&str]) -> Vec<Value> {
        let output = Arc::new(Mutex::new(Vec::new()));
        serve(engine, lines.join("\n").as_bytes(), output.clone()).unwrap();
        let output = output.lock().unwrap();
        String::from_utf8_lossy(&output)
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn ask(engine: &Arc<Engine>, line: &str) -> Value {
        handle(engine, &serde_json::from_str(line).unwrap()).unwrap()
    }

    fn stateless(method: &str, version: &str, mut params: Value) -> String {
        params["_meta"] = json!({VERSION_KEY: version, CAPABILITIES_KEY: {}});
        json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string()
    }

    #[test]
    fn answers_the_handshake_and_survives_bad_messages() {
        let (disk, data) = (TestDir::new(), TestDir::new());
        let init = |id: u8, version: &str| {
            format!(
                r#"{{"jsonrpc":"2.0","id":{id},"method":"initialize","params":{{"protocolVersion":"{version}"}}}}"#
            )
        };
        let replies = served(
            engine_on(&disk, &data),
            &[
                &init(1, "2025-06-18"),
                &init(2, "1999-01-01"),
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                r#"{"jsonrpc":"2.0","method":"notifications/unheard_of"}"#,
                r#"{"jsonrpc":"2.0","id":9,"result":{}}"#,
                "",
                "{not json",
                "[]",
                r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#,
                r#"{"jsonrpc":"2.0","id":3,"method":"resources/list"}"#,
                "\u{feff}{\"jsonrpc\":\"2.0\",\"id\":\"four\",\"method\":\"ping\"}\r",
            ],
        );

        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(replies[1]["result"]["protocolVersion"], HANDSHAKE[0]);
        let codes: Vec<&Value> = replies[2..6].iter().map(|r| &r["error"]["code"]).collect();
        assert_eq!(
            codes,
            [
                PARSE_ERROR,
                INVALID_REQUEST,
                INVALID_REQUEST,
                METHOD_NOT_FOUND
            ]
        );
        assert_eq!(
            replies[6],
            json!({"jsonrpc": "2.0", "id": "four", "result": {}})
        );
        assert_eq!(replies.len(), 7);
    }

    #[test]
    fn serves_the_stateless_revision() {
        let (disk, data) = (TestDir::new(), TestDir::new());
        let engine = engine_on(&disk, &data);

        let found = ask(&engine, &stateless("server/discover", STATELESS, json!({})));
        assert_eq!(found["result"]["supportedVersions"], json!(versions()));
        assert_eq!(found["result"]["resultType"], "complete");

        let tools = ask(&engine, &stateless("tools/list", STATELESS, json!({})));
        let tools = &tools["result"];
        assert_eq!(tools["cacheScope"], "public");
        assert_eq!(tools["tools"][0]["name"], "list_disks");
        assert_eq!(tools["tools"][1]["name"], "open_folder");

        let listed = stateless("tools/call", STATELESS, json!({"name": "list_disks"}));
        let listed = ask(&engine, &listed);
        assert_eq!(listed["result"]["structuredContent"][0]["path"], "T:\\");

        let old = ask(&engine, &stateless("tools/list", "1900-01-01", json!({})));
        assert_eq!(old["error"]["code"], UNSUPPORTED_VERSION);
        assert_eq!(old["error"]["data"]["requested"], "1900-01-01");
        let bare = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list",
                          "params": {"_meta": {VERSION_KEY: STATELESS}}});
        let bare = ask(&engine, &bare.to_string());
        assert_eq!(bare["error"]["code"], INVALID_PARAMS);
    }

    #[test]
    fn a_waiting_call_holds_up_neither_others_nor_the_end() {
        let (disk, data) = (TestDir::new(), TestDir::new());
        let engine = engine_on(&disk, &data);
        engine.list_disks();
        engine.stall(disk.path().to_str().unwrap());

        let replies = served(
            engine,
            &[
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"open_folder","arguments":{"path":"T:"}}}"#,
                r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
            ],
        );

        // Back while the call still waits for its scan.
        assert_eq!(replies, [json!({"jsonrpc": "2.0", "id": 2, "result": {}})]);
    }

    #[test]
    fn tool_errors_tell_the_model_what_to_change() {
        let (disk, data) = (TestDir::new(), TestDir::new());
        disk.file("sub/file.bin", 1024);
        let engine = engine_on(&disk, &data);
        let call = |params: Value| {
            let line = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params});
            ask(&engine, &line.to_string())
        };

        let open =
            call(json!({"name": "open_folder", "arguments": {"path": "t:\\", "limit": null}}));
        let open = &open["result"];
        assert_eq!(open["structuredContent"]["items"][0]["name"], "sub");
        let text: Value =
            serde_json::from_str(open["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(text, open["structuredContent"]);
        // An array isn't an object, so it is only in the text here.
        let listed = call(json!({"name": "list_disks"}));
        assert!(listed["result"].get("structuredContent").is_none());
        assert_eq!(listed["result"]["isError"], false);

        for (arguments, expected) in [
            (json!({}), "`path` is required"),
            (json!({"path": 3}), "`path` is required"),
            (json!({"path": "T:\\nope"}), "was not found"),
            (json!({"path": "nope"}), "not a full path"),
            (json!({"path": "T:", "limit": 0}), "`limit`"),
            (json!({"path": "T:", "limit": "5"}), "`limit`"),
            (json!({"path": "T:", "refresh": "yes"}), "`refresh`"),
            (
                json!({"path": "T:", "delete": true}),
                "Unknown argument `delete`",
            ),
        ] {
            let reply = call(json!({"name": "open_folder", "arguments": arguments}));
            assert_eq!(reply["result"]["isError"], true, "{reply}");
            let text = reply["result"]["content"][0]["text"].as_str().unwrap();
            assert!(text.contains(expected), "{text}");
        }
        for params in [
            json!({"name": "delete_folder"}),
            json!({"arguments": {}}),
            json!({"name": "list_disks", "arguments": [1]}),
        ] {
            assert_eq!(call(params)["error"]["code"], INVALID_PARAMS);
        }
    }
}
