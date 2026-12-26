use super::*;
use serde_json::json;

#[test]
fn discovery_only_reads_the_configured_origin_without_authentication() {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let env = Environment::new(&format!("{origin}/api/v1"), &origin).unwrap();
    let server = std::thread::spawn(move || {
        let (mut conn, _) = listener.accept().unwrap();
        let headers = BufReader::new(&mut conn)
            .lines()
            .map_while(std::result::Result::ok)
            .take_while(|line| !line.is_empty())
            .collect::<Vec<_>>();
        assert!(headers[0].starts_with("GET /.well-known/puppyone "));
        assert!(
            !headers
                .iter()
                .any(|h| h.to_lowercase().starts_with("authorization:"))
        );
        let payload = json!({"schemaVersion":1,"apiBase":"https://other.invalid/api/v1",
            "capabilities":{"personalComputers":true,"cloudComputers":true,"billing":false,
            "inference":"operator","screenRelay":false,"cloudScreen":false,"isolatedAgents":false}}).to_string();
        write!(conn,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",payload.len()).unwrap();
    });
    let caps = env.discover_capabilities().unwrap();
    assert!(caps.cloud_computers && !caps.cloud_screen && !caps.billing);
    assert_eq!(caps.inference, Inference::Operator);
    assert_eq!(env.api(), format!("{origin}/api/v1"));
    server.join().unwrap();
}

#[test]
fn discovery_keeps_cloud_and_personal_independent() {
    let mut document = json!({"schemaVersion":1, "capabilities":{
        "personalComputers":true, "cloudComputers":false, "screenRelay":true,
        "billing":false, "inference":"native"}});
    let caps = DeploymentCapabilities::parse(&document).unwrap();
    assert!(caps.personal_computers && caps.screen_relay);
    assert!(!caps.cloud_screen && !caps.isolated_agents && !caps.billing);
    document["capabilities"]["cloudComputers"] = json!(true);
    assert!(
        DeploymentCapabilities::parse(&document)
            .unwrap()
            .cloud_screen
    );
    document["capabilities"]["cloudScreen"] = json!(false);
    document["capabilities"]["isolatedAgents"] = json!(false);
    let caps = DeploymentCapabilities::parse(&document).unwrap();
    assert!(caps.cloud_computers && !caps.cloud_screen && !caps.isolated_agents);
    document["capabilities"]["billing"] = json!("false");
    assert!(DeploymentCapabilities::parse(&document).is_err());
    document["schemaVersion"] = json!(2);
    assert!(DeploymentCapabilities::parse(&document).is_err());
}
