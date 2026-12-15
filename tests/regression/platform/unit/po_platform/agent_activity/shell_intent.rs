use super::*;
use core::prelude::v1::test;
fn paths(command: &str) -> Vec<String> {
    extract_read_paths(command)
}
#[test]
fn literal_read_commands_name_their_files() {
    assert_eq!(
        paths("cat README.md src/main.rs"),
        ["README.md", "src/main.rs"]
    );
    assert_eq!(paths("head -n 20 notes.txt | wc -l"), ["notes.txt"]);
    assert_eq!(paths("LC_ALL=C nl -ba 'a b.txt'"), ["a b.txt"]);
    assert_eq!(paths("stat -f %z file.bin"), ["file.bin"]);
    assert_eq!(paths("od -A x -t x1 data.bin"), ["data.bin"]);
    assert_eq!(paths("/usr/bin/sed -n 1,20p src/lib.rs"), ["src/lib.rs"]);
    assert_eq!(paths("sed -e s/a/b/ in.txt"), ["in.txt"]);
    assert_eq!(paths("sed -f script.sed in.txt"), ["script.sed", "in.txt"]);
    assert_eq!(
        paths("grep -n TODO src/a.rs src/b.rs"),
        ["src/a.rs", "src/b.rs"]
    );
    assert_eq!(paths("grep -e TODO src/a.rs"), ["src/a.rs"]);
    assert_eq!(
        paths("cat a.txt\ncat b.txt && cat a.txt"),
        ["a.txt", "b.txt"]
    );
    assert_eq!(paths("tail -c 80 notes.md | od -An -t x1"), ["notes.md"]);
    assert_eq!(paths("tail -20 notes.md && wc -l notes.md"), ["notes.md"]);
    assert_eq!(
        paths("cat 'notes with spaces.md'"),
        ["notes with spaces.md"]
    );
    assert_eq!(paths("sed -n '1,220p' notes.md"), ["notes.md"]);
}
#[test]
fn anything_that_depends_on_shell_state_fails_closed() {
    for command in [
        "cat $HOME/x",
        "cat `pwd`/x",
        "cat <(echo)",
        "cat a > b",
        "cd src && cat main.rs",
        "cat 'unbalanced",
        "cat a &",
        "cat *.rs",
        "cat ~/x",
        "sed -i s/a/b/ file",
        "rg pattern",
        "grep --weird x file",
        "python read.py",
        "python3 script.py note.md",
        "sed -i '' 's/old/new/' notes.md",
        "cat \"$TARGET\"",
        "cat $(resolve-file)",
        "cat https://example.com/x",
        "cat - /dev/null",
        "",
    ] {
        assert!(paths(command).is_empty(), "{command:?}");
    }
}
#[test]
fn only_shell_tools_are_projected() {
    let input = serde_json::json!({ "command": "cat a.txt" });
    assert_eq!(project_read_paths("Bash", &input), ["a.txt"]);
    assert_eq!(project_read_paths("exec_command", &input), ["a.txt"]);
    assert!(project_read_paths("Read", &input).is_empty());
    assert!(project_read_paths("bash", &serde_json::json!({ "command": 1 })).is_empty());
}
