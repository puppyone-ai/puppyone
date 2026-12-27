use super::*;
use crate::application::computers::{Device, parse_catalog};

const DEVICE: &str = "43124816-c549-4a0d-9608-88ae1778aad8";
const REGISTRATION: &str = "12134816-c549-4a0d-9608-88ae1778aad8";
const FOLDER: &str = "55554816-c549-4a0d-9608-88ae1778aad8";
const OTHER: &str = "22224816-c549-4a0d-9608-88ae1778aad8";

fn device() -> Device {
    parse_catalog(&serde_json::json!({"devices": [{
        "id":REGISTRATION,"device_id":DEVICE,"name":"Win","platform":"win32",
        "state":"active","online":true,
        "folders":[
            {"id":FOLDER,"name":"Project","state":"active","revision":7,"capabilities":["folder.read","folder.write","folder.shell"]},
            {"id":OTHER,"name":"Extra","state":"active","revision":2,"capabilities":["folder.read","folder.write","folder.shell"]}
        ]
    }]})).unwrap().remove(0)
}

fn live() -> CommandChoice {
    let d = device();
    CommandChoice::live(
        &account_key("https://a.test", "user"),
        DEVICE,
        REGISTRATION,
        "Win",
        [
            Target::resolve(&d, FOLDER).unwrap(),
            Target::resolve(&d, OTHER).unwrap(),
        ],
    )
}

#[test]
fn restore_is_exact_and_never_adds_a_new_scope() {
    let mut saved = live().snapshot();
    saved.commands.truncate(1);
    let narrow = live().restore(&saved).unwrap();
    assert_eq!(narrow.snapshot(), saved);
    assert!(live().contains(&narrow));
    assert!(!narrow.contains(&live()));
    for corrupt in [
        |x: &mut ChatComputer| x.account = account_key("https://b.test", "user"),
        |x: &mut ChatComputer| x.account = account_key("https://a.test", "other"),
        |x: &mut ChatComputer| x.device = OTHER.into(),
        |x: &mut ChatComputer| x.registration = OTHER.into(),
        |x: &mut ChatComputer| x.alias = "changed".into(),
        |x: &mut ChatComputer| x.commands[0].1 += 1,
        |x: &mut ChatComputer| x.commands.clear(),
        |x: &mut ChatComputer| x.commands.push(x.commands[0].clone()),
    ] {
        let mut invalid = saved.clone();
        corrupt(&mut invalid);
        assert!(live().restore(&invalid).is_none());
    }
}

#[test]
fn a_read_target_and_another_registration_cannot_become_commands() {
    let d = device();
    let saved = live().snapshot();
    let reader = Target::readable(&d, FOLDER).unwrap();
    assert!(
        CommandChoice::live(&saved.account, DEVICE, REGISTRATION, "Win", [reader])
            .targets
            .is_empty()
    );
    let targets = live().targets;
    assert!(
        CommandChoice::live(&saved.account, DEVICE, OTHER, "Win", targets)
            .targets
            .is_empty()
    );
}
