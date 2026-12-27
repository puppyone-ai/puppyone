use super::*;

#[test]
fn encodes_screen_commands_to_compact_datachannel_json() {
    assert_eq!(
        encode_input_command(ScreenCommand::Pointer {
            mask: 1,
            x: 512,
            y: 384
        }),
        r#"{"t":"p","m":1,"x":512,"y":384}"#
    );
    assert_eq!(
        encode_input_command(ScreenCommand::Key {
            down: true,
            keysym: 65
        }),
        r#"{"t":"k","d":true,"s":65}"#
    );
    assert_eq!(
        encode_input_command(ScreenCommand::Resize {
            width: 1024,
            height: 768
        }),
        r#"{"t":"r","w":1024,"h":768}"#
    );
}
