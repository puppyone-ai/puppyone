use super::*;
#[test]
fn edges_follow_the_closest_relative_distance() {
    assert_eq!(closest_edge(0., 0., 400., 200., 20., 100.), Edge::Left);
    assert_eq!(closest_edge(0., 0., 400., 200., 390., 100.), Edge::Right);
    assert_eq!(closest_edge(0., 0., 400., 200., 200., 10.), Edge::Top);
    assert_eq!(closest_edge(0., 0., 400., 200., 200., 195.), Edge::Bottom);
    assert_eq!(Edge::Right.split(), (Axis::Horizontal, true));
}
#[test]
fn insertion_uses_tab_centres() {
    let tabs = [(0., 100.), (103., 100.), (206., 100.)];
    assert_eq!(insertion_index(&tabs, 10.), 0);
    assert_eq!(insertion_index(&tabs, 60.), 1);
    assert_eq!(insertion_index(&tabs, 260.), 3);
}
