mod common;
mod conformance;
mod golden;
mod play;

#[test]
fn render_copies_share_only_identical_kernels() {
    let a = crate::decoded::shared();
    let b = crate::decoded::shared();
    let model = a.decode(common::bytes(None, 1.0)).unwrap();
    let copy = b.decode(common::bytes(None, 1.0)).unwrap();
    let changed = b.decode(common::bytes(None, 0.5)).unwrap();
    let taps = model.anchor(0, 0, 0).unwrap().0;
    assert!(std::ptr::eq(taps, copy.anchor(0, 0, 0).unwrap().0));
    assert_ne!(taps, changed.anchor(0, 0, 0).unwrap().0);
    assert!(b.decode(vec![0; 32]).is_none());
}
