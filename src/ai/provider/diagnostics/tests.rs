use super::*;
use std::cell::RefCell;

struct Fixture {
    store: Store,
    config: AiProviderConfig,
}
impl Fixture {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("provider-diagnostics-{}.db", uuid::Uuid::new_v4()));
        let store = Store::open(&path).unwrap();
        let id = store
            .save_ai_provider_config(
                None,
                "fixture",
                "openai-compatible",
                "http://127.0.0.1:1",
                "fixture",
                "key",
                0.1,
                None,
            )
            .unwrap();
        let config = store.provider_capability_config(&id).unwrap();
        Self { store, config }
    }
    fn provider(&self, retry: bool, action: Option<Box<dyn FnOnce()>>) -> DiagnosticProvider {
        DiagnosticProvider::new(
            &self.store,
            &self.config,
            None,
            Box::new(Reply {
                retry,
                action: RefCell::new(action),
            }),
        )
        .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.store.path);
    }
}

struct Reply {
    retry: bool,
    action: RefCell<Option<Box<dyn FnOnce()>>>,
}
impl AiProvider for Reply {
    fn generate_reply_with_tools(
        &self,
        _: Vec<ContextMessage>,
        _: Option<&[ToolSpec]>,
    ) -> Result<AiReply> {
        unreachable!()
    }
    fn generate_observed(
        &self,
        messages: Vec<ContextMessage>,
        tools: Option<&[ToolSpec]>,
        observer: &mut dyn FnMut(ProviderEvent<'_>) -> Result<()>,
    ) -> Result<AiReply> {
        let meter = OpenAiCompatibleProvider::new(OpenAiCompatibleConfig::default())?;
        let report = meter.request_budget_report(&messages, tools)?.unwrap();
        observer(ProviderEvent::Poll)?;
        observer(ProviderEvent::Budget {
            attempt: 1,
            trigger: "initial",
            report: &report,
        })?;
        if self.retry {
            observer(ProviderEvent::Budget {
                attempt: 2,
                trigger: "upstream_context_window_rejection",
                report: &report,
            })?;
        }
        if let Some(action) = self.action.borrow_mut().take() {
            action();
        }
        Ok(AiReply {
            usage: Some(TokenUsage {
                prompt_tokens: 123,
                completion_tokens: 45,
                total_tokens: 168,
                prompt_cached_tokens: Some(20),
            }),
            ..AiReply::text("complete")
        })
    }
}

#[test]
fn physical_attempts_usage_and_recovery_are_shared_without_a_chat_run() {
    let fixture = Fixture::new();
    let scope = crate::ai::generation::ExecutionScope::enter(&fixture.store);
    let provider = fixture.provider(true, None);
    provider
        .generate_reply(vec![ContextMessage::new("user", "hello")])
        .unwrap();
    let error = provider
        .generate_reply(vec![ContextMessage::new("user", "again")])
        .unwrap_err();
    assert!(error.is::<crate::ai::generation::ExecutionLimit>());
    let attempts: Vec<(String, Option<String>)> = fixture
        .store
        .connection
        .prepare("SELECT status,usage_json FROM ai_request_attempts ORDER BY rowid")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(attempts.len(), 3);
    assert_eq!(attempts[0], ("retried".into(), None));
    assert_eq!(attempts[1].0, "completed");
    assert_eq!(
        serde_json::from_str::<Value>(attempts[1].1.as_ref().unwrap()).unwrap()["prompt_cached_tokens"],
        20
    );
    assert_eq!(attempts[2].0, "stopped");
    drop(scope);
    provider
        .generate_reply(vec![ContextMessage::new("user", "new execution")])
        .unwrap();
}

#[test]
fn expired_requests_are_recovered_without_touching_healthy_leases_or_replaying() {
    let fixture = Fixture::new();
    fixture.store.connection.execute("INSERT INTO ai_request_diagnostics(id,execution_id,provider_id,model,status,started_at,lease_until) VALUES('expired','old-execution','fixture','fixture','running',0,0),('healthy','other-execution','fixture','fixture','running',unixepoch(),unixepoch()+600)",[]).unwrap();
    fixture
        .store
        .connection
        .execute(
            "INSERT INTO ai_request_attempts VALUES('expired',1,'initial','{}','started',NULL)",
            [],
        )
        .unwrap();
    let reopened = Store::open(&fixture.store.path).unwrap();
    let provider = DiagnosticProvider::new(
        &reopened,
        &fixture.config,
        None,
        Box::new(Reply {
            retry: false,
            action: RefCell::new(None),
        }),
    )
    .unwrap();
    provider
        .generate_reply(vec![ContextMessage::new("user", "new request")])
        .unwrap();
    for (id, status) in [("expired", "interrupted"), ("healthy", "running")] {
        assert_eq!(
            fixture
                .store
                .connection
                .query_row(
                    "SELECT status FROM ai_request_diagnostics WHERE id=?1",
                    [id],
                    |row| row.get::<_, String>(0)
                )
                .unwrap(),
            status
        );
    }
    assert_eq!(
        fixture
            .store
            .connection
            .query_row("SELECT COUNT(*) FROM ai_request_attempts", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        2
    );
}

#[test]
fn expired_or_cancelled_late_results_never_complete_but_actual_usage_survives() {
    for cancel in [false, true] {
        let fixture = Fixture::new();
        let path = fixture.store.path.clone();
        let provider = fixture.provider(false,Some(Box::new(move || {
            let connection = Store::open(&path).unwrap();
            if cancel {
                connection.connection.execute("UPDATE ai_request_diagnostics SET status='cancelled',finished_at=unixepoch() WHERE status='running'",[]).unwrap();
                connection.connection.execute("UPDATE ai_request_attempts SET status='cancelled' WHERE status='started'",[]).unwrap();
            } else {
                connection.connection.execute("UPDATE ai_request_diagnostics SET lease_until=0 WHERE status='running'",[]).unwrap();
            }
        })));
        assert!(
            provider
                .generate_reply(vec![ContextMessage::new("user", "hello")])
                .is_err()
        );
        let (status,usage):(String,String) = fixture.store.connection.query_row("SELECT r.status,a.usage_json FROM ai_request_diagnostics r JOIN ai_request_attempts a ON a.request_id=r.id",[],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();
        assert_ne!(status, "completed");
        assert_eq!(
            serde_json::from_str::<Value>(&usage).unwrap()["prompt_tokens"],
            123
        );
    }
}

#[test]
fn observer_cancellation_before_send_is_terminal_and_not_retried() {
    let fixture = Fixture::new();
    let error = fixture
        .provider(false, None)
        .generate_observed(
            vec![ContextMessage::new("user", "hello")],
            None,
            &mut |_| Err(crate::storage::chat_runs::ChatRunStopped.into()),
        )
        .unwrap_err();
    assert!(error.is::<crate::storage::chat_runs::ChatRunStopped>());
    assert_eq!(
        fixture
            .store
            .connection
            .query_row("SELECT status FROM ai_request_diagnostics", [], |row| {
                row.get::<_, String>(0)
            })
            .unwrap(),
        "cancelled"
    );
    assert_eq!(
        fixture
            .store
            .connection
            .query_row("SELECT COUNT(*) FROM ai_request_attempts", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn configuration_change_during_response_rejects_old_result_and_keeps_usage() {
    let fixture = Fixture::new();
    let path = fixture.store.path.clone();
    let provider_id = fixture.config.id.clone();
    let provider = fixture.provider(
        false,
        Some(Box::new(move || {
            Store::open(&path)
                .unwrap()
                .save_provider_capacity(&provider_id, Some(4096), Some(512))
                .unwrap();
        })),
    );
    assert!(
        provider
            .generate_reply(vec![ContextMessage::new("user", "hello")])
            .unwrap_err()
            .is::<crate::ai::generation::ExecutionLimit>()
    );
    let (status,usage):(String,String) = fixture.store.connection.query_row("SELECT r.status,a.usage_json FROM ai_request_diagnostics r JOIN ai_request_attempts a ON a.request_id=r.id",[],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();
    assert_eq!(status, "stopped");
    assert_eq!(
        serde_json::from_str::<Value>(&usage).unwrap()["prompt_tokens"],
        123
    );
}

#[test]
fn cancellation_during_response_blocks_failover_and_late_answer_publication() {
    let mut fixture = Fixture::new();
    let conversation = fixture
        .store
        .create_conversation(Some("cancel"), None)
        .unwrap();
    let input = fixture
        .store
        .send_message(&conversation, "user", "original question", None)
        .unwrap();
    let run = fixture
        .store
        .create_chat_run(&conversation, &input, "cancel", "worker")
        .unwrap();
    fixture.store.chat_run_identity = Some(crate::ai::generation::RunIdentity {
        id: run.id.clone(),
        owner: "worker".into(),
        started_at: std::time::Instant::now(),
    });
    let path = fixture.store.path.clone();
    let run_id = run.id.clone();
    let conversation_id = conversation.clone();
    let first = fixture.provider(
        false,
        Some(Box::new(move || {
            Store::open(&path)
                .unwrap()
                .cancel_chat_run(&conversation_id, &run_id)
                .unwrap();
        })),
    );
    let second = fixture.provider(
        false,
        Some(Box::new(|| panic!("cancelled run must not fail over"))),
    );
    let chain = FailoverProvider::new(vec![
        FailoverEntry::new("cancel-first", "first", Box::new(first)),
        FailoverEntry::new("cancel-second", "second", Box::new(second)),
    ])
    .with_store(&fixture.store);
    assert!(
        chain
            .generate_reply(vec![ContextMessage::new("user", "hello")])
            .unwrap_err()
            .is::<crate::storage::chat_runs::ChatRunStopped>()
    );
    assert_eq!(
        fixture
            .store
            .connection
            .query_row("SELECT COUNT(*) FROM ai_request_diagnostics", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
    let usage: String = fixture
        .store
        .connection
        .query_row("SELECT usage_json FROM ai_request_attempts", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&usage).unwrap()["completion_tokens"],
        45
    );
    assert!(
        fixture
            .store
            .finish_chat_run(&run.id, "worker", "completed", Some("late response"), None)
            .is_err()
    );
    assert_eq!(fixture.store.list_messages(&conversation).unwrap().len(), 1);
}

#[test]
fn process_exit_after_paid_dispatch_leaves_unknown_attempt_without_automatic_replay() {
    if let Ok(path) = std::env::var("ELSEWHEN_DIAGNOSTIC_CRASH_FIXTURE") {
        let store = Store::open(std::path::Path::new(&path)).unwrap();
        let config = store
            .provider_capability_config(
                &std::env::var("ELSEWHEN_DIAGNOSTIC_CRASH_PROVIDER").unwrap(),
            )
            .unwrap();
        let provider = DiagnosticProvider::new(
            &store,
            &config,
            None,
            Box::new(Reply {
                retry: false,
                action: RefCell::new(Some(Box::new(|| std::process::exit(32)))),
            }),
        )
        .unwrap();
        provider
            .generate_reply(vec![ContextMessage::new("user", "original")])
            .unwrap();
        panic!("child should exit at dispatch");
    }
    let fixture = Fixture::new();
    let exit = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact","ai::provider::diagnostics::tests::process_exit_after_paid_dispatch_leaves_unknown_attempt_without_automatic_replay"])
        .env("ELSEWHEN_DIAGNOSTIC_CRASH_FIXTURE",&fixture.store.path)
        .env("ELSEWHEN_DIAGNOSTIC_CRASH_PROVIDER",&fixture.config.id)
        .stdout(std::process::Stdio::null()).status().unwrap();
    assert_eq!(exit.code(), Some(32));
    let reopened = Store::open(&fixture.store.path).unwrap();
    let (request, status, usage): (String, String, Option<String>) = reopened
        .connection
        .query_row(
            "SELECT request_id,status,usage_json FROM ai_request_attempts",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(status, "started");
    assert_eq!(usage, None);
    reopened
        .connection
        .execute(
            "UPDATE ai_request_diagnostics SET lease_until=0 WHERE id=?1",
            [&request],
        )
        .unwrap();
    fixture
        .provider(false, None)
        .generate_reply(vec![ContextMessage::new("user", "new request")])
        .unwrap();
    assert_eq!(
        reopened
            .connection
            .query_row(
                "SELECT status FROM ai_request_attempts WHERE request_id=?1",
                [&request],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
        "interrupted"
    );
    assert_eq!(
        reopened
            .connection
            .query_row("SELECT COUNT(*) FROM ai_request_attempts", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        2
    );
}

fn server(responses: Vec<(u16, Value)>) -> (String, std::thread::JoinHandle<Vec<Value>>) {
    use std::io::{BufRead, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, body) in responses {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(std::time::Instant::now() < deadline, "missing HTTP attempt");
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut reader = std::io::BufReader::new(socket.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut payload = vec![0; length];
            reader.read_exact(&mut payload).unwrap();
            requests.push(serde_json::from_slice(&payload).unwrap());
            let body = body.to_string();
            write!(socket,"HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
        requests
    });
    (address, worker)
}

#[test]
fn actual_transports_record_overflow_recovery_and_usage_for_background_requests() {
    for kind in ["openai-compatible", "ollama"] {
        let fixture = Fixture::new();
        let success = if kind == "ollama" {
            serde_json::json!({"message":{"content":"done"},"prompt_eval_count":50,"eval_count":5})
        } else {
            serde_json::json!({"choices":[{"message":{"content":"done"},"finish_reason":"stop"}],"usage":{"prompt_tokens":50,"completion_tokens":5,"total_tokens":55}})
        };
        let (url, worker) = server(vec![
            (
                400,
                serde_json::json!({"error":{"code":"context_length_exceeded","message":"input token limit exceeded"}}),
            ),
            (200, success),
        ]);
        let mut config = fixture.config.clone();
        config.base_url = url;
        config.provider_type = kind.into();
        config.context_window = Some(65536);
        config.max_tokens = Some(512);
        let provider = super::super::configured_provider(&fixture.store, &config, None).unwrap();
        let reply = provider
            .generate_reply(vec![
                ContextMessage::new("system", "rules"),
                ContextMessage::new("user", "old history ".repeat(2000)),
                ContextMessage::new("assistant", "old answer"),
                ContextMessage::new("user", "current input"),
            ])
            .unwrap();
        assert_eq!(reply.content, "done");
        let requests = worker.join().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests[1].to_string().len() < requests[0].to_string().len());
        let rows: Vec<(i64, String, String)> = fixture
            .store
            .connection
            .prepare("SELECT attempt,trigger,status FROM ai_request_attempts ORDER BY attempt")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![
                (1, "initial".into(), "retried".into()),
                (
                    2,
                    "upstream_context_window_rejection".into(),
                    "completed".into()
                )
            ]
        );
    }
}

#[test]
fn failover_keeps_each_channels_diagnostics_and_classifies_authentication() {
    let fixture = Fixture::new();
    let (url, worker) = server(vec![
        (
            401,
            serde_json::json!({"error":"secret must not reach diagnostics"}),
        ),
        (
            200,
            serde_json::json!({"choices":[{"message":{"content":"done"}}]}),
        ),
    ]);
    let mut config = fixture.config.clone();
    config.base_url = url;
    let first = super::super::configured_provider(&fixture.store, &config, None).unwrap();
    config.id = fixture
        .store
        .save_ai_provider_config(
            None,
            "second-channel",
            "openai-compatible",
            &config.base_url,
            "fixture",
            "key",
            0.1,
            None,
        )
        .unwrap();
    let second = super::super::configured_provider(&fixture.store, &config, None).unwrap();
    let chain = FailoverProvider::new(vec![
        FailoverEntry::new("first-fixture", "first", first),
        FailoverEntry::new("second-fixture", "second", second),
    ])
    .with_store(&fixture.store);
    assert_eq!(
        chain
            .generate_reply(vec![ContextMessage::new("user", "hello")])
            .unwrap()
            .content,
        "done"
    );
    assert_eq!(worker.join().unwrap().len(), 2);
    let rows: Vec<(String, Option<String>)> = fixture
        .store
        .connection
        .prepare("SELECT status,error_kind FROM ai_request_diagnostics ORDER BY rowid")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        rows,
        vec![
            ("failed".into(), Some("authentication".into())),
            ("completed".into(), None)
        ]
    );
}
