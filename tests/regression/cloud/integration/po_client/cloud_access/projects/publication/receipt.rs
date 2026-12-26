use super::*;
use core::prelude::v1::test;
use serde_json::json;
use std::sync::Mutex;

const ID: &str = "11111111-1111-4111-8111-111111111111";
const REMOTE: &str = "https://api.puppyone.test/git/project-1.git";

fn oid() -> String {
    "a".repeat(40)
}
fn record() -> Record {
    let mut record = super::super::initial_record(
        &super::super::Request {
            root: "/repo".into(),
            api_base_url: "https://api.puppyone.test/api/v1".into(),
            user_id: "user-1".into(),
            organization_id: "org-1".into(),
            project_name: "Untitled Project".into(),
            source_branch: "main".into(),
            operation_id: None,
            action: super::super::Action::Initialize,
        },
        "fingerprint",
        &oid(),
    );
    record.project_id = Some("project-1".into());
    record.canonical_remote_url = Some(REMOTE.into());
    record.credential_username = Some("x-puppyone-token".into());
    record.attempt.attempt_id = ID.into();
    record
}
fn envelope() -> Value {
    let main = base64::engine::general_purpose::STANDARD.encode("refs/heads/main");
    json!({"data": {
        "project_id": "project-1", "request_key": ID, "status": "committed",
        "result": {"project_id": "project-1", "status": "committed", "refs": [{
            "name_b64": main, "observed": {"kind": "absent"}, "new": {"kind": "oid", "oid": oid()},
        }]},
    }})
}
/// Answers every read with one response, recording what was asked.
struct Answer(Option<(u16, Value)>, Mutex<Vec<(String, String)>>);
impl Fetch for Answer {
    fn get(&self, url: &url::Url, authorization: &str) -> Option<(u16, Value)> {
        self.1
            .lock()
            .unwrap()
            .push((url.to_string(), authorization.to_owned()));
        self.0.clone()
    }
}
fn answer(status: u16, body: Value) -> Answer {
    Answer(Some((status, body)), Mutex::default())
}
const LOST: &str =
    "error: RPC failed; curl 28 Operation timed out\nfatal: the remote end hung up unexpectedly";

/// `lost push response resolves by the bound receipt without ref
/// discovery or backoff`: the attempt's receipt under the canonical
/// remote, read once with the operation's credential, settles the push.
#[test]
fn a_lost_push_response_resolves_by_its_receipt_without_reading_the_ref() {
    let fetch = answer(200, envelope());
    let receipt = initial_push_receipt(&fetch, &record(), "pwg_secret");
    assert_eq!(receipt, Ok(Some(oid())));
    let asked = fetch.1.into_inner().unwrap();
    let basic = base64::engine::general_purpose::STANDARD.encode("x-puppyone-token:pwg_secret");
    assert_eq!(
        asked,
        [(
            format!("{REMOTE}/operations/{ID}"),
            format!("Basic {basic}")
        )]
    );
    let settled = crate::cloud_access::projects::publication::git::settle_failed_push(
        LOST,
        &oid(),
        receipt,
        || panic!("no ref discovery"),
    );
    assert_eq!(settled, Ok(()));
}

/// `does not accept a {project, attempt, commit, ref, pending, absent,
/// redirect} mismatch as success`.
#[test]
fn a_receipt_that_does_not_bind_this_attempt_says_nothing() {
    let other = base64::engine::general_purpose::STANDARD.encode("refs/heads/other");
    for fault in [
        "project", "attempt", "commit", "ref", "pending", "absent", "redirect",
    ] {
        let mut value = envelope();
        let data = &mut value["data"];
        match fault {
            "project" => data["project_id"] = json!("another-project"),
            "attempt" => data["request_key"] = json!("22222222-2222-4222-8222-222222222222"),
            "commit" => data["result"]["refs"][0]["new"]["oid"] = json!("b".repeat(40)),
            "ref" => data["result"]["refs"][0]["name_b64"] = json!(other),
            "pending" => {
                data["status"] = json!("pending");
                data["result"] = Value::Null;
            }
            _ => {}
        }
        let status = match fault {
            "absent" => 404,
            "redirect" => 302,
            _ => 200,
        };
        let fetch = answer(status, value);
        assert_eq!(
            initial_push_receipt(&fetch, &record(), "pwg_secret"),
            Ok(None),
            "{fault}"
        );
    }
    // No response at all says nothing either.
    let silent = Answer(None, Mutex::default());
    assert_eq!(initial_push_receipt(&silent, &record(), "s"), Ok(None));
    // Never a credential to a URL that is not the canonical remote's.
    let mut elsewhere = record();
    elsewhere.canonical_remote_url = Some("http://example.test/git/project-1.git".into());
    let fetch = answer(200, envelope());
    assert_eq!(initial_push_receipt(&fetch, &elsewhere, "s"), Ok(None));
    assert!(fetch.1.into_inner().unwrap().is_empty());
}

/// `a durable rejection terminates reconciliation`: Cloud's rejection of
/// this attempt fails the push for good, read once.
#[test]
fn a_durable_rejection_fails_the_push() {
    let mut value = envelope();
    value["data"]["status"] = json!("rejected");
    value["data"]["result"]["status"] = json!("rejected");
    let fetch = answer(200, value);
    let receipt = initial_push_receipt(&fetch, &record(), "pwg_secret");
    assert_eq!(receipt.as_ref().map_err(|e| e.code), Err(Code::PushFailed));
    assert_eq!(fetch.1.into_inner().unwrap().len(), 1);
    let settled = crate::cloud_access::projects::publication::git::settle_failed_push(
        LOST,
        &oid(),
        receipt,
        || None,
    );
    let error = settled.unwrap_err();
    assert_eq!((error.code, error.retryable), (Code::PushFailed, true));
    // A limit refusal still says what to change.
    let limit = crate::cloud_access::projects::publication::git::settle_failed_push(
        "remote: error: pack exceeds maximum allowed size",
        &oid(),
        Err(PublishError::new(Code::PushFailed, "rejected", true)),
        || None,
    );
    assert_eq!(limit.unwrap_err().code, Code::PushLimitExceeded);
}

/// The receipt over HTTP asks once, without cache, and never follows a
/// redirect.
#[test]
fn the_http_receipt_is_uncached_and_never_follows_a_redirect() {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let mut requests = Vec::new();
        for _ in 0..1 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                head.push_str(&line);
            }
            requests.push(head);
            let body = "{}";
            write!(
                    stream,
                    "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/elsewhere\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
        }
        requests
    });
    let url = url::Url::parse(&format!(
        "http://127.0.0.1:{port}/git/project-1.git/operations/{ID}"
    ))
    .unwrap();
    let answered = Http.get(&url, "Basic c2VjcmV0");
    assert_eq!(answered.map(|(status, _)| status), Some(302));
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 1, "the redirect is not followed");
    let head = requests[0].to_lowercase();
    assert!(head.starts_with(&format!("get /git/project-1.git/operations/{ID}")));
    assert!(head.contains("cache-control: no-store"), "{head}");
    assert!(head.contains("authorization: basic c2vjcmv0"), "{head}");
}
