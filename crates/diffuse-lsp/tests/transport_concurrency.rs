use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use cove_system::command::{ProcessCommand, ProcessEvent};
use diffuse_lsp::byte_stream::LspMessageFramer;
use diffuse_lsp::configuration::LanguageServerConfiguration;
use diffuse_lsp::lsp::client::LspClient;
use diffuse_lsp::lsp::transport::LanguageServerTransport;

#[test]
fn idle_read_allows_initialization_and_single_shutdown() {
    let (reading, reader_started) = mpsc::channel();
    let stopped = Arc::new(AtomicUsize::new(0));
    let root = std::env::temp_dir();
    let mut configuration = LanguageServerConfiguration::new(
        ProcessCommand::new(PathBuf::from("fixture-lsp"), root.clone()),
        root,
    );
    configuration.connect = Some(Box::new({
        let stopped = stopped.clone();
        move |_| {
            let (output, events) = mpsc::channel();
            let mut reading = Some(reading.clone());
            let events = std::iter::from_fn(move || {
                if let Some(reading) = reading.take() {
                    let _ = reading.send(());
                }
                events.recv().ok()
            });
            let responses = output.clone();
            let stopped = stopped.clone();
            Ok(LanguageServerTransport::new(
                Box::new(events),
                move |frame| {
                    let start = frame
                        .windows(4)
                        .position(|part| part == b"\r\n\r\n")
                        .unwrap()
                        + 4;
                    let request: serde_json::Value =
                        serde_json::from_slice(&frame[start..]).unwrap();
                    if let Some(id) = request.get("id") {
                        let response = serde_json::json!({
                            "id": id,
                            "jsonrpc": "2.0",
                            "result": { "capabilities": {} },
                        });
                        responses
                            .send(Ok(ProcessEvent::Stdout(LspMessageFramer::frame(
                                &serde_json::to_vec(&response).unwrap(),
                            ))))
                            .unwrap();
                    }
                    Ok(())
                },
                move || {
                    stopped.fetch_add(1, Ordering::SeqCst);
                    let _ = output.send(Ok(ProcessEvent::Exited(0)));
                },
            ))
        }
    }));
    let client = Arc::new(LspClient::new(configuration));
    client.start(None, None).unwrap();
    reader_started.recv_timeout(Duration::from_secs(5)).unwrap();

    let (initialized, result) = mpsc::channel();
    let initializing = std::thread::spawn({
        let client = client.clone();
        move || initialized.send(client.initialize()).unwrap()
    });
    result
        .recv_timeout(Duration::from_secs(5))
        .expect("write while reader waits")
        .unwrap();
    initializing.join().unwrap();
    client.stop();
    assert_eq!(stopped.load(Ordering::SeqCst), 1);
}
