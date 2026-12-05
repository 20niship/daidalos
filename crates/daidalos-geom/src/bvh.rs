//! 要素の外接箱の BVH。干渉チェック・断面・ピッキングの候補を絞る。

use daidalos_core::{Document, ElementId};

use crate::{Aabb, Geometry};

const LEAF: usize = 4;

pub struct Bvh {
    nodes: Vec<Node>,
    items: Vec<(ElementId, Aabb)>,
}

struct Node {
    bounds: Aabb,
    /// 葉なら items[start..end]、節なら子の添字
    kind: Kind,
}

enum Kind {
    Leaf(usize, usize),
    Inner(usize, usize),
}

impl Bvh {
    pub fn new(items: Vec<(ElementId, Aabb)>) -> Bvh {
        let mut b = Bvh {
            nodes: Vec::new(),
            items,
        };
        if !b.items.is_empty() {
            b.build(0, b.items.len());
        }
        b
    }

    /// 形状を持つ全要素から作る
    pub fn from_doc(doc: &Document) -> Bvh {
        Bvh::new(
            doc.query::<(&ElementId, &Geometry)>()
                .iter()
                .map(|(id, g)| (*id, g.bounds))
                .collect(),
        )
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn build(&mut self, start: usize, end: usize) -> usize {
        let bounds = self.items[start..end].iter().fold(Aabb::EMPTY, |b, (_, x)| b.union(x));
        let i = self.nodes.len();
        self.nodes.push(Node {
            bounds,
            kind: Kind::Leaf(start, end),
        });
        if end - start > LEAF {
            let mut c = Aabb::EMPTY;
            for (_, x) in &self.items[start..end] {
                c.add(x.center());
            }
            let axis = (0..3)
                .max_by(|&a, &b| (c.max[a] - c.min[a]).total_cmp(&(c.max[b] - c.min[b])))
                .expect("3 軸");
            let mid = (start + end) / 2;
            self.items[start..end]
                .select_nth_unstable_by(mid - start, |a, b| a.1.center()[axis].total_cmp(&b.1.center()[axis]));
            let l = self.build(start, mid);
            let r = self.build(mid, end);
            self.nodes[i].kind = Kind::Inner(l, r);
        }
        i
    }

    /// 外接箱が `b` と重なる要素
    pub fn query(&self, b: &Aabb) -> Vec<ElementId> {
        let mut out = Vec::new();
        let mut stack = if self.nodes.is_empty() { vec![] } else { vec![0] };
        while let Some(i) = stack.pop() {
            let n = &self.nodes[i];
            if !n.bounds.intersects(b) {
                continue;
            }
            match n.kind {
                Kind::Leaf(s, e) => out.extend(
                    self.items[s..e]
                        .iter()
                        .filter(|(_, x)| x.intersects(b))
                        .map(|(id, _)| *id),
                ),
                Kind::Inner(l, r) => stack.extend([l, r]),
            }
        }
        out
    }

    /// 外接箱が重なる要素の組(ID の小さい方が先)
    pub fn pairs(&self) -> Vec<(ElementId, ElementId)> {
        let mut out = Vec::new();
        for (id, b) in &self.items {
            out.extend(self.query(b).into_iter().filter(|o| id < o).map(|o| (*id, o)));
        }
        out.sort_unstable();
        out
    }
}
