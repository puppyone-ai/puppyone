use super::Command;

#[test]
fn commands_carry_typed_payloads_and_compare_by_value() {
    let a = Command::new("task", 3usize);
    assert_eq!(a.payload::<usize>(), Some(&3));
    assert_eq!(a.payload::<u32>(), None);
    assert_eq!(a, Command::new("task", 3usize));
    assert_ne!(a, Command::new("task", 4usize));
    assert_ne!(a, Command::new("table", 3usize));
}
