//! SolidCore で直方体どうしのブーリアンができることの最小確認。

use solidcraft_kernel::{BoolOp, boolean, box_solid, measure};
use solidcraft_kernel_api::Vec3;

#[test]
fn box_boolean() {
    // 2×2×2 の箱を 2 つ、x 方向に 1 ずらして重ねる。重なりは 1×2×2 = 4
    let v = |x, y, z| Vec3::new(x, y, z);
    let a = box_solid(v(0.0, 0.0, 0.0), v(2.0, 2.0, 2.0)).unwrap();
    let b = box_solid(v(1.0, 0.0, 0.0), v(3.0, 2.0, 2.0)).unwrap();
    let vol = |op| measure(&boolean(&a, &b, op).unwrap().unwrap()).unwrap().volume;
    assert!((vol(BoolOp::Union) - 12.0).abs() < 1e-6);
    assert!((vol(BoolOp::Cut) - 4.0).abs() < 1e-6);
    assert!((vol(BoolOp::Intersect) - 4.0).abs() < 1e-6);
}
