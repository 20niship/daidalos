use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Deref;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use arrow_array::RecordBatch;
use bevy_ecs::entity::Entity;
use bevy_ecs::query::{QueryData, QueryState, ROQueryItem};
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::components::TypeRef;
use crate::registry::{Entry, Registry};
use crate::{ComponentInfo, Data, ElementId, Error, Result};

/// 1 つの変更。Undo では逆向きに適用する
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Change {
    Spawn(ElementId),
    Despawn(ElementId),
    Set {
        id: ElementId,
        component: String,
        before: Option<Value>,
        after: Option<Value>,
    },
}

impl Change {
    fn inverse(&self) -> Change {
        match self {
            Change::Spawn(id) => Change::Despawn(*id),
            Change::Despawn(id) => Change::Spawn(*id),
            Change::Set {
                id,
                component,
                before,
                after,
            } => Change::Set {
                id: *id,
                component: component.clone(),
                before: after.clone(),
                after: before.clone(),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Ui,
    Python,
    Mcp,
    Http,
    Cli,
    Script,
    Plugin,
    /// Rust から直接(テスト・ヘッドレス)
    Api,
}

/// Tx を発行したコマンドの情報
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Op {
    pub command: String,
    pub args: Value,
    pub source: Source,
}

impl Op {
    pub fn new(command: &str, source: Source) -> Self {
        Self {
            command: command.into(),
            args: Value::Null,
            source,
        }
    }

    pub fn args(mut self, args: Value) -> Self {
        self.args = args;
        self
    }
}

/// 操作ログの 1 行。マクロ記録の元データ
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpRecord {
    pub label: String,
    pub op: Op,
    /// UNIX 時刻(ミリ秒)
    pub time_ms: u64,
}

struct Committed {
    changes: Vec<Change>,
}

/// 最後の保存から変わったもの。`daidalos-store` が差分保存に使う
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dirty {
    /// 追加・削除された要素(要素ごと書き直す)
    pub elements: BTreeSet<ElementId>,
    pub components: BTreeSet<(ElementId, String)>,
}

/// モデル全体。`bevy_ecs::World` を包み、変更を Tx に限る
pub struct Document {
    world: World,
    registry: Arc<Registry>,
    ids: HashMap<ElementId, Entity>,
    next_id: u64,
    undo: Vec<Committed>,
    redo: Vec<Committed>,
    oplog: Vec<OpRecord>,
    /// 未登録 component のデータ。読み込んだバイト列のまま保存時に書き戻す
    unknown: BTreeMap<String, BTreeMap<ElementId, Vec<u8>>>,
    /// 必要なプラグインと版。保存ファイルに記録する
    plugins: BTreeMap<String, String>,
    /// 導出の再計算に渡す、Tx・Undo・Redo で変わった (要素, component)
    changed: Vec<(ElementId, String)>,
    dirty: Dirty,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    pub fn new() -> Self {
        let mut doc = Self {
            world: World::new(),
            registry: Arc::default(),
            ids: HashMap::new(),
            next_id: 1,
            undo: Vec::new(),
            redo: Vec::new(),
            oplog: Vec::new(),
            unknown: BTreeMap::new(),
            plugins: BTreeMap::new(),
            changed: Vec::new(),
            dirty: Dirty::default(),
        };
        crate::components::register(&mut doc);
        doc
    }

    // ---- component の登録 ----

    pub fn register<T: Data>(&mut self, info: ComponentInfo) -> Result<()> {
        self.plugins.entry(info.plugin.clone()).or_default();
        Arc::make_mut(&mut self.registry).add::<T>(info)
    }

    pub fn component_info(&self, name: &str) -> Option<&ComponentInfo> {
        self.registry.get(name).ok().map(|e| &e.info)
    }

    pub fn components(&self) -> impl Iterator<Item = &ComponentInfo> {
        self.registry.entries.iter().map(|e| &e.info)
    }

    pub fn name_of<T: 'static>(&self) -> Option<&str> {
        self.registry.name_of::<T>()
    }

    fn entry_of<T: 'static>(&self) -> Result<&Entry> {
        let name = self
            .name_of::<T>()
            .ok_or_else(|| Error::Unregistered(std::any::type_name::<T>().into()))?;
        self.registry.get(name)
    }

    // ---- 読み取り ----

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn contains(&self, id: ElementId) -> bool {
        self.ids.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// 全要素の ID(昇順)
    pub fn elements(&self) -> Vec<ElementId> {
        let mut v: Vec<_> = self.ids.keys().copied().collect();
        v.sort_unstable();
        v
    }

    /// 次に払い出す ID。削除した ID を再利用しないため保存する
    pub fn next_id(&self) -> u64 {
        self.next_id
    }

    pub fn entity(&self, id: ElementId) -> Option<Entity> {
        self.ids.get(&id).copied()
    }

    pub fn get<T: Data>(&self, id: ElementId) -> Option<&T> {
        self.world.get::<T>(self.entity(id)?)
    }

    /// 要素の値、なければタイプ要素(`TypeRef`)の値。タイプのパラメータを要素側で上書きできる
    pub fn get_inherited<T: Data>(&self, id: ElementId) -> Option<&T> {
        self.get::<T>(id).or_else(|| self.get::<T>(self.get::<TypeRef>(id)?.0))
    }

    pub fn get_value(&self, id: ElementId, component: &str) -> Result<Option<Value>> {
        let e = self.entity(id).ok_or(Error::NoElement(id))?;
        Ok((self.registry.get(component)?.get)(&self.world, e))
    }

    /// 列指向のクエリ。例: `doc.query::<(&ElementId, &Name)>().iter().filter(..)`
    pub fn query<D: QueryData>(&self) -> DocQuery<'_, D> {
        DocQuery {
            state: self.world.try_query::<D>(),
            world: &self.world,
        }
    }

    /// component 1 つを Arrow の表にする。列は `id` と component のフィールド
    pub fn to_arrow(&self, component: &str) -> Result<RecordBatch> {
        Ok((self.registry.get(component)?.arrow)(&self.world)?.unwrap_or_else(crate::arrow::empty))
    }

    pub fn oplog(&self) -> &[OpRecord] {
        &self.oplog
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    /// 直近の Undo の `n` 件を 1 つにまとめる(連動で別の Tx になったものを、操作 1 回で戻せるようにする)
    pub fn merge_last_undo(&mut self, n: usize) {
        if n < 2 || self.undo.len() < n {
            return;
        }
        let at = self.undo.len() - n;
        let rest: Vec<Committed> = self.undo.drain(at + 1..).collect();
        for c in rest {
            self.undo[at].changes.extend(c.changes);
        }
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// 読み取り専用の複製。別スレッドへ渡して並行に読める
    pub fn snapshot(&self) -> Snapshot {
        // ponytail: 全要素をコピーする。大きなモデルで重くなったら列単位のコピーオンライトにする
        let mut doc = Document {
            world: World::new(),
            registry: self.registry.clone(),
            ids: HashMap::with_capacity(self.ids.len()),
            next_id: self.next_id,
            undo: Vec::new(),
            redo: Vec::new(),
            oplog: Vec::new(),
            unknown: self.unknown.clone(),
            plugins: self.plugins.clone(),
            changed: Vec::new(),
            dirty: Dirty::default(),
        };
        for (&id, &src) in &self.ids {
            let dst = doc.world.spawn(id).id();
            doc.ids.insert(id, dst);
            for e in &self.registry.entries {
                (e.copy)(&self.world, src, &mut doc.world, dst);
            }
        }
        Snapshot(doc)
    }

    /// `steps` 手前の状態の複製(今の Undo 履歴を逆にたどる)。導出(形状など)は作り直しが必要で、`take_changes` に変わった項目が残る
    pub fn snapshot_back(&self, steps: usize) -> Snapshot {
        let mut s = self.snapshot();
        for c in self.undo.iter().rev().take(steps) {
            for ch in c.changes.iter().rev() {
                s.0.apply_raw(&ch.inverse()).expect("Undo の差分は必ず適用できる");
            }
        }
        s
    }

    // ---- 変更 ----

    pub fn begin(&mut self, label: &str) -> Tx<'_> {
        Tx {
            doc: self,
            label: label.into(),
            changes: Vec::new(),
            done: false,
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(c) = self.undo.pop() else { return false };
        for ch in c.changes.iter().rev() {
            self.apply_raw(&ch.inverse()).expect("Undo の差分は必ず適用できる");
        }
        self.redo.push(c);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(c) = self.redo.pop() else { return false };
        for ch in &c.changes {
            self.apply_raw(ch).expect("Redo の差分は必ず適用できる");
        }
        self.undo.push(c);
        true
    }

    /// ChangeSet のうち `keep` が真のものだけを 1 つの Tx で適用する
    pub fn apply(&mut self, cs: &ChangeSet, op: Op, keep: impl Fn(usize, &Proposed) -> bool) -> Result<()> {
        let mut tx = self.begin(&cs.label);
        for (i, p) in cs.entries.iter().enumerate() {
            if keep(i, p) {
                tx.set_value(p.id, &p.component, p.value.clone())?;
            }
        }
        tx.commit(op);
        Ok(())
    }

    /// 導出の再計算に使う。前回呼んでから変わった (要素, component) を返して空にする
    pub fn take_changes(&mut self) -> Vec<(ElementId, String)> {
        std::mem::take(&mut self.changed)
    }

    /// 導出 component を書く。導出は入力から作り直せるので Undo には積まない
    pub fn set_derived<T: Data>(&mut self, id: ElementId, value: Option<T>) -> Result<()> {
        let name = self.entry_of::<T>()?.info.name.clone();
        let e = self.entity(id).ok_or(Error::NoElement(id))?;
        match value {
            Some(v) => {
                self.world.entity_mut(e).insert(v);
            }
            None => {
                self.world.entity_mut(e).remove::<T>();
            }
        }
        self.dirty.components.insert((id, name));
        Ok(())
    }

    // ---- 保存・読み込み用(`daidalos-store`) ----

    pub fn plugins(&self) -> &BTreeMap<String, String> {
        &self.plugins
    }

    /// プラグインの版を記録する。読み込んだファイルが要求するプラグインもここに入る
    pub fn set_plugin_version(&mut self, plugin: &str, version: &str) {
        self.plugins.insert(plugin.into(), version.into());
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty != Dirty::default()
    }

    pub fn take_dirty(&mut self) -> Dirty {
        std::mem::take(&mut self.dirty)
    }

    /// component を保存用のバイト列にする。未登録のものは読み込んだときのバイト列
    pub fn encode(&self, id: ElementId, component: &str) -> Option<Vec<u8>> {
        match self.registry.get(component) {
            Ok(e) => (e.encode)(&self.world, self.entity(id)?),
            Err(_) => self.unknown.get(component)?.get(&id).cloned(),
        }
    }

    /// 要素が持つ component の名前(未登録のものを含む)
    pub fn component_names(&self, id: ElementId) -> Vec<String> {
        let Some(e) = self.entity(id) else { return Vec::new() };
        let known = self
            .registry
            .entries
            .iter()
            .filter(|x| (x.get)(&self.world, e).is_some());
        let unknown = self.unknown.iter().filter(|(_, m)| m.contains_key(&id));
        known
            .map(|x| x.info.name.clone())
            .chain(unknown.map(|(n, _)| n.clone()))
            .collect()
    }

    /// 保存されている component 名すべて(未登録を含む)
    pub fn stored_component_names(&self) -> Vec<(String, String)> {
        let known = self
            .registry
            .entries
            .iter()
            .map(|e| (e.info.name.clone(), e.info.plugin.clone()));
        known
            .chain(self.unknown.keys().map(|n| (n.clone(), String::new())))
            .collect()
    }

    /// 読み込み: ID を指定して要素を作る。履歴には残さない
    pub fn load_element(&mut self, id: ElementId) {
        self.spawn_raw(id);
        self.next_id = self.next_id.max(id.0 + 1);
    }

    /// 読み込み: バイト列から component を付ける。未登録なら保持だけする
    pub fn load_component(&mut self, id: ElementId, component: &str, bytes: &[u8]) -> Result<()> {
        let e = self.entity(id).ok_or(Error::NoElement(id))?;
        match self.registry.get(component) {
            Ok(x) => (x.decode)(&mut self.world, e, bytes),
            Err(_) => {
                self.unknown
                    .entry(component.into())
                    .or_default()
                    .insert(id, bytes.to_vec());
                Ok(())
            }
        }
    }

    /// 読み込みの最後に呼ぶ。履歴と差分を空にし、ID の払い出し位置を戻す
    pub fn finish_load(&mut self, next_id: u64, oplog: Vec<OpRecord>) {
        self.next_id = self.next_id.max(next_id);
        self.oplog = oplog;
        self.undo.clear();
        self.redo.clear();
        self.dirty = Dirty::default();
        self.changed = self
            .ids
            .keys()
            .flat_map(|&id| self.component_names(id).into_iter().map(move |n| (id, n)))
            .collect();
    }

    // ---- 内部 ----

    fn spawn_raw(&mut self, id: ElementId) {
        let e = self.world.spawn(id).id();
        self.ids.insert(id, e);
    }

    fn apply_raw(&mut self, ch: &Change) -> Result<()> {
        match ch {
            Change::Spawn(id) => {
                self.spawn_raw(*id);
                self.dirty.elements.insert(*id);
            }
            Change::Despawn(id) => {
                let e = self.ids.remove(id).ok_or(Error::NoElement(*id))?;
                self.world.despawn(e);
                self.dirty.elements.insert(*id);
            }
            Change::Set {
                id, component, after, ..
            } => {
                let e = self.entity(*id).ok_or(Error::NoElement(*id))?;
                let x = self.registry.get(component)?;
                match after {
                    Some(v) => (x.set)(&mut self.world, e, v.clone())?,
                    None => (x.remove)(&mut self.world, e),
                }
                self.dirty.components.insert((*id, component.clone()));
                self.changed.push((*id, component.clone()));
            }
        }
        Ok(())
    }
}

/// [`Document::query`] の結果
pub struct DocQuery<'w, D: QueryData> {
    state: Option<QueryState<D>>,
    world: &'w World,
}

impl<'w, D: QueryData> DocQuery<'w, D> {
    pub fn iter(&self) -> impl Iterator<Item = ROQueryItem<'w, '_, D>> {
        self.state.iter().flat_map(|s| s.iter_manual(self.world))
    }
}

/// トランザクション。`commit` で 1 つの Undo になる。commit せずに捨てると元に戻す
pub struct Tx<'a> {
    doc: &'a mut Document,
    label: String,
    changes: Vec<Change>,
    done: bool,
}

impl Tx<'_> {
    pub fn doc(&self) -> &Document {
        self.doc
    }

    pub fn spawn(&mut self) -> ElementId {
        let id = ElementId(self.doc.next_id);
        self.doc.next_id += 1;
        self.push(Change::Spawn(id)).expect("新しい ID の要素は必ず作れる");
        id
    }

    pub fn despawn(&mut self, id: ElementId) -> Result<()> {
        let e = self.doc.entity(id).ok_or(Error::NoElement(id))?;
        let present: Vec<_> = self
            .doc
            .registry
            .entries
            .iter()
            .filter_map(|x| Some((x.info.name.clone(), (x.get)(&self.doc.world, e)?)))
            .collect();
        for (component, before) in present {
            self.push(Change::Set {
                id,
                component,
                before: Some(before),
                after: None,
            })?;
        }
        self.push(Change::Despawn(id))
    }

    pub fn set<T: Data>(&mut self, id: ElementId, value: T) -> Result<()> {
        let name = self.doc.entry_of::<T>()?.info.name.clone();
        self.set_value(id, &name, Some(serde_json::to_value(value)?))
    }

    pub fn remove<T: Data>(&mut self, id: ElementId) -> Result<()> {
        let name = self.doc.entry_of::<T>()?.info.name.clone();
        self.set_value(id, &name, None)
    }

    /// 名前で値を設定する(`None` で外す)。値が変わらなければ何もしない
    pub fn set_value(&mut self, id: ElementId, component: &str, value: Option<Value>) -> Result<()> {
        let before = self.doc.get_value(id, component)?;
        if before == value {
            return Ok(());
        }
        self.push(Change::Set {
            id,
            component: component.into(),
            before,
            after: value,
        })
    }

    pub fn commit(mut self, op: Op) {
        self.done = true;
        if self.changes.is_empty() {
            return;
        }
        let time_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        self.doc.oplog.push(OpRecord {
            label: std::mem::take(&mut self.label),
            op,
            time_ms,
        });
        self.doc.undo.push(Committed {
            changes: std::mem::take(&mut self.changes),
        });
        self.doc.redo.clear();
    }

    fn push(&mut self, ch: Change) -> Result<()> {
        self.doc.apply_raw(&ch)?;
        self.changes.push(ch);
        Ok(())
    }
}

impl Drop for Tx<'_> {
    fn drop(&mut self) {
        if !self.done {
            for ch in self.changes.iter().rev() {
                let _ = self.doc.apply_raw(&ch.inverse());
            }
        }
    }
}

/// 適用前の変更の 1 項目。`value` が `None` なら component を外す
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Proposed {
    pub id: ElementId,
    pub component: String,
    pub value: Option<Value>,
}

/// ジョブ・最適化・Python が返す適用前の変更。`Document::apply` で一部だけ適用できる
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChangeSet {
    pub label: String,
    pub entries: Vec<Proposed>,
}

impl ChangeSet {
    pub fn new(label: &str) -> Self {
        Self {
            label: label.into(),
            entries: Vec::new(),
        }
    }

    pub fn set<T: Data>(&mut self, doc: &Document, id: ElementId, value: &T) -> Result<()> {
        let component = doc.entry_of::<T>()?.info.name.clone();
        self.entries.push(Proposed {
            id,
            component,
            value: Some(serde_json::to_value(value)?),
        });
        Ok(())
    }

    /// 今のドキュメントに対する差分の一覧(変わらない項目は除く)
    pub fn diff(&self, doc: &Document) -> Result<Vec<Change>> {
        let mut out = Vec::new();
        for p in &self.entries {
            let before = doc.get_value(p.id, &p.component)?;
            if before != p.value {
                out.push(Change::Set {
                    id: p.id,
                    component: p.component.clone(),
                    before,
                    after: p.value.clone(),
                });
            }
        }
        Ok(out)
    }
}

/// ある時点の読み取り専用のモデル
pub struct Snapshot(Document);

impl Snapshot {
    /// 読み取り専用をやめて、文書として取り出す
    pub fn into_document(self) -> Document {
        self.0
    }
}

impl Deref for Snapshot {
    type Target = Document;
    fn deref(&self) -> &Document {
        &self.0
    }
}
