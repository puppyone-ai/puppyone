use super::*;
use core::prelude::v1::test;

#[test]
fn the_clipping_view_has_its_own_hit_test() {
    let class = clip_class();
    assert!(std::ptr::eq(class, clip_class()));
    let hit_test = objc2::sel!(hitTest:);
    let own = class.instance_method(hit_test).unwrap();
    let view = objc2::class!(NSView).instance_method(hit_test).unwrap();
    assert!(!std::ptr::eq(own, view));
    assert!(std::ptr::eq(
        class.superclass().unwrap(),
        objc2::class!(NSView)
    ));
}
