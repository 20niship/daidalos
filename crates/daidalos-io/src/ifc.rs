//! IFC 4.3(`IFC4X3_ADD2`)の共通部分: GlobalId、書き出すエンティティの属性数、Kind との対応。

use daidalos_core::components::Kind;

pub const SCHEMA: &str = "IFC4X3_ADD2";

/// 要素の GlobalId の名前空間(上位 64 bit)。下位 64 bit が `ElementId`
const NS_ELEMENT: u64 = 0x0DA1_DA10_5E1E_0001;
/// 構造・関係など ElementId を持たないエンティティの名前空間(下位は書き出しの通し番号)
const NS_AUX: u64 = 0x0DA1_DA10_5E1E_0002;

const B64: &[u8; 64] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz_$";

/// 128 bit を IFC の 22 文字の base64 にする(先頭の 1 文字だけ 2 bit)
pub fn guid(ns: u64, n: u64) -> String {
    let v = ((ns as u128) << 64) | n as u128;
    let mut s = String::with_capacity(22);
    s.push(B64[((v >> 126) & 3) as usize] as char);
    for i in 0..21 {
        s.push(B64[((v >> (120 - 6 * i)) & 63) as usize] as char);
    }
    s
}

pub fn element_guid(id: u64) -> String {
    guid(NS_ELEMENT, id)
}

pub fn aux_guid(n: u64) -> String {
    guid(NS_AUX, n)
}

/// GlobalId から `ElementId` の数値を戻す(daidalos が書いたものだけ)
pub fn element_of_guid(g: &str) -> Option<u64> {
    if g.len() != 22 {
        return None;
    }
    let mut v: u128 = 0;
    for (i, c) in g.bytes().enumerate() {
        let d = B64.iter().position(|b| *b == c)? as u128;
        v = if i == 0 { d } else { (v << 6) | d };
    }
    ((v >> 64) as u64 == NS_ELEMENT).then_some(v as u64)
}

/// 書き出す・読み込むエンティティの属性数(IFC4X3_ADD2)。構文検査に使う
pub fn attr_count(ty: &str) -> Option<usize> {
    Some(match ty {
        "IFCPROJECT" => 9,
        "IFCSITE" => 14,
        "IFCBUILDING" => 12,
        "IFCBUILDINGSTOREY" => 10,
        "IFCCOLUMN"
        | "IFCBEAM"
        | "IFCWALL"
        | "IFCSLAB"
        | "IFCROOF"
        | "IFCSTAIR"
        | "IFCMEMBER"
        | "IFCDUCTSEGMENT"
        | "IFCPIPESEGMENT"
        | "IFCPIPEFITTING"
        | "IFCDUCTFITTING"
        | "IFCVALVE"
        | "IFCFLOWTERMINAL"
        | "IFCBUILDINGELEMENTPROXY"
        | "IFCOPENINGELEMENT" => 9,
        "IFCDOOR" | "IFCWINDOW" => 13,
        "IFCREINFORCINGBAR" => 14,
        "IFCGRID" => 11,
        "IFCGRIDAXIS" => 3,
        "IFCALIGNMENT" => 8,
        "IFCALIGNMENTHORIZONTAL" | "IFCALIGNMENTVERTICAL" => 7,
        "IFCALIGNMENTSEGMENT" => 8,
        "IFCALIGNMENTHORIZONTALSEGMENT" | "IFCALIGNMENTVERTICALSEGMENT" => 9,
        "IFCGEOGRAPHICELEMENT" => 9,
        "IFCRELAGGREGATES"
        | "IFCRELNESTS"
        | "IFCRELCONTAINEDINSPATIALSTRUCTURE"
        | "IFCRELVOIDSELEMENT"
        | "IFCRELFILLSELEMENT"
        | "IFCRELDEFINESBYPROPERTIES" => 6,
        "IFCPROPERTYSET" => 5,
        "IFCELEMENTQUANTITY" => 6,
        "IFCPROPERTYSINGLEVALUE" => 4,
        "IFCQUANTITYLENGTH" => 5,
        "IFCLOCALPLACEMENT" => 2,
        "IFCAXIS2PLACEMENT3D" => 3,
        "IFCAXIS2PLACEMENT2D" => 2,
        "IFCCARTESIANPOINT" | "IFCDIRECTION" | "IFCPOLYLINE" => 1,
        "IFCCARTESIANPOINTLIST3D" => 2,
        "IFCPOLYGONALFACESET" => 4,
        "IFCINDEXEDPOLYGONALFACE" => 1,
        "IFCTRIANGULATEDFACESET" => 5,
        "IFCEXTRUDEDAREASOLID" => 4,
        "IFCISHAPEPROFILEDEF" => 10,
        "IFCRECTANGLEHOLLOWPROFILEDEF" => 8,
        "IFCRECTANGLEPROFILEDEF" => 5,
        "IFCCIRCLEHOLLOWPROFILEDEF" => 5,
        "IFCCIRCLEPROFILEDEF" => 4,
        "IFCARBITRARYCLOSEDPROFILEDEF" => 3,
        "IFCPRODUCTDEFINITIONSHAPE" => 3,
        "IFCSHAPEREPRESENTATION" => 4,
        "IFCGEOMETRICREPRESENTATIONCONTEXT" => 6,
        "IFCGEOMETRICREPRESENTATIONSUBCONTEXT" => 10,
        "IFCUNITASSIGNMENT" => 1,
        "IFCSIUNIT" => 4,
        _ => return None,
    })
}

/// IFC のクラス名(大文字)から対応する Kind
pub fn kind_of_class(class: &str) -> Option<Kind> {
    Some(match class {
        "IFCCOLUMN" => Kind::Column,
        "IFCBEAM" => Kind::Beam,
        "IFCMEMBER" => Kind::Brace,
        "IFCWALL" | "IFCWALLSTANDARDCASE" => Kind::Wall,
        "IFCSLAB" | "IFCSLABSTANDARDCASE" => Kind::Slab,
        "IFCROOF" => Kind::Roof,
        "IFCREINFORCINGBAR" => Kind::Rebar,
        "IFCSTAIR" => Kind::Stair,
        "IFCDOOR" | "IFCWINDOW" | "IFCOPENINGELEMENT" => Kind::Opening,
        "IFCDUCTSEGMENT" => Kind::Duct,
        "IFCPIPESEGMENT" => Kind::Pipe,
        "IFCFLOWTERMINAL" | "IFCBUILDINGELEMENTPROXY" | "IFCPIPEFITTING" | "IFCDUCTFITTING" | "IFCVALVE" => {
            Kind::Equipment
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_is_stable_and_invertible() {
        let a = element_guid(7);
        assert_eq!(a.len(), 22);
        assert_eq!(a, element_guid(7));
        assert_ne!(a, element_guid(8));
        assert_eq!(element_of_guid(&a), Some(7));
        assert_eq!(element_of_guid(&aux_guid(7)), None);
        assert!(a.bytes().all(|c| B64.contains(&c)));
    }
}
