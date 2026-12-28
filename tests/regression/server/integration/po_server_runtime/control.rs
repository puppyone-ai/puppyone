use super::super::identity::{KeyStore, MemoryKeys};
use super::*;
use std::time::Duration;

/// The App reaches its host with the token, the host borrows the App's
/// person for its Cloud calls, and a client without the token is refused.
#[test]
fn the_app_drives_its_server_over_the_control_socket() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("host-service");
    let keys = Arc::new(MemoryKeys::default());
    let host = ServerService::new(
        dir.clone(),
        vec![],
        "0.4.0",
        None,
        Arc::new(move || {
            struct Same(Arc<MemoryKeys>);
            impl KeyStore for Same {
                fn put(&self, i: &str, s: &[u8]) -> Result<(), String> {
                    self.0.put(i, s)
                }
                fn get(&self, i: &str) -> Result<Option<Vec<u8>>, String> {
                    self.0.get(i)
                }
                fn delete(&self, i: &str) -> Result<(), String> {
                    self.0.delete(i)
                }
            }
            Box::new(Same(keys.clone())) as Box<dyn KeyStore>
        }),
        None,
    );
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
            let (stop, mut stopped) = mpsc::unbounded_channel();
            tokio::spawn(serve(dir.clone(), host.clone(), stop));
            let mut tries = 0;
            while !paths(&dir).1.exists() || local_ipc::connect(&paths(&dir).0).await.is_err() {
                tries += 1;
                assert!(tries < 200);
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            // Only this user reaches the directory, the socket and the token.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
                let (socket, token) = paths(&dir);
                assert_eq!(mode(&dir), 0o700);
                assert_eq!(mode(&token), 0o600);
                assert_eq!(mode(&socket), 0o600);
            }
            let asked = Arc::new(Mutex::new(Vec::<Value>::new()));
            let seen = asked.clone();
            let handler: Handler = Arc::new(move |method, params| {
                let seen = seen.clone();
                Box::pin(async move {
                    match method.as_str() {
                        "session" => Ok(json!({"user_id": "1e8a6c52-2222-4b3a-9c3f-6b5a4c3d2e1f",
                            "session_generation": "g", "api_base_url": "https://api.puppyone.ai/api/v1"})),
                        "api" => {
                            let reply = json!({"device_id":params["init"]["body"]["identity"]["device_id"],
                                "registration_id":"0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f"});
                            seen.lock().unwrap().push(params);
                            Ok(reply)
                        }
                        _ => Err("Unknown method.".into()),
                    }
                })
            });
            let app = connect(&dir, "desktop", handler.clone(), Arc::new(|_, _| {}), || {})
                .await
                .unwrap();
            let status = app.call("status", json!({})).await.unwrap();
            assert_eq!(status["state"], "off");
            app.call("configure", json!({"apiBase": "https://api.puppyone.ai/api/v1"}))
                .await
                .unwrap();
            let owner = app
                .call("identityRegister", json!({"name": "Mac", "platform": "darwin"}))
                .await
                .unwrap();
            assert_eq!(owner["deviceId"], "0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f");
            assert_eq!(asked.lock().unwrap()[0]["route"], "/hosts/devices");
            // Observers may read, never change.
            let second = connect(&dir, "desktop", handler, Arc::new(|_, _| {}), || {})
                .await.unwrap();
            let same = second.call("identityRegister", json!({"name":"Mac", "platform":"darwin"}))
                .await.unwrap();
            assert_eq!(same, owner);
            assert_eq!(asked.lock().unwrap().len(), 1);
            let foreign = connect(&dir, "desktop", Arc::new(|_, _| Box::pin(async {
                Ok(json!({"user_id":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
                          "api_base_url":"https://api.puppyone.ai/api/v1","session_generation":"b"}))
            })), Arc::new(|_, _| {}), || {}).await.unwrap();
            assert!(foreign.call("identityRegister", json!({"name":"Mac","platform":"darwin"}))
                .await.is_err());
            assert!(second.call("stopSharing", json!({})).await.is_ok());
            assert_eq!(app.call("identityRegister", json!({"name":"Mac","platform":"darwin"}))
                .await.unwrap(), owner);
            drop(foreign);
            drop(second);
            // Closing a second UI must not unbind the first UI. A probe
            // released without a successful action must free its client slot.
            for _ in 0..8 {
                let probe = connect(&dir, "client", Arc::new(|_, _| Box::pin(async { Ok(Value::Null) })),
                    Arc::new(|_, _| {}), || {}).await.unwrap();
                assert!(probe.call("status", json!({})).await.is_ok());
                drop(probe);
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(host.signed_in().is_some());
            let observer = connect(&dir, "client", Arc::new(|_, _| Box::pin(async { Err("no".into()) })), Arc::new(|_, _| {}), || {})
                .await
                .unwrap();
            assert!(observer.call("stopSharing", json!({})).await.is_err());
            assert!(observer.call("status", json!({})).await.is_ok());
            // The wrong token: no welcome.
            std::fs::write(paths(&dir).1, "wrong").unwrap();
            assert!(connect(&dir, "desktop", Arc::new(|_, _| Box::pin(async { Ok(Value::Null) })), Arc::new(|_, _| {}), || {}).await.is_err());
            app.call("shutdown", json!({})).await.unwrap();
            assert!(stopped.recv().await.is_some());
        });
}
