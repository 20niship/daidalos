use std::sync::Arc;

use arrow_array::{Array, ArrayRef, RecordBatch, StructArray, UInt64Array};
use arrow_schema::{DataType, Field, FieldRef, Schema};
use bevy_ecs::world::World;
use serde_arrow::schema::{SchemaLike, TracingOptions};
use serde_arrow::utils::{Item, Items};

use crate::{Data, ElementId, Error, Result};

pub(crate) fn empty() -> RecordBatch {
    let schema = Schema::new(vec![Field::new("id", DataType::UInt64, false)]);
    RecordBatch::try_new(Arc::new(schema), vec![Arc::new(UInt64Array::from(Vec::<u64>::new()))]).expect("id 列だけの表")
}

/// component `T` を持つ要素を `id` 列 + `T` のフィールド列にする。構造体でない `T` は 1 列(`value`)
pub(crate) fn export<T: Data>(world: &World) -> Result<Option<RecordBatch>> {
    let Some(mut q) = world.try_query::<(&ElementId, &T)>() else {
        return Ok(None);
    };
    let (ids, items): (Vec<u64>, Vec<&T>) = q.iter(world).map(|(id, c)| (id.0, c)).unzip();
    if items.is_empty() {
        return Ok(None);
    }
    let err = |e: serde_arrow::Error| Error::Arrow(e.to_string());
    let opts = TracingOptions::default()
        .enums_without_data_as_strings(true)
        .allow_null_fields(true);
    // 型から作れないもの(中身次第の型)だけ値から推定する
    let fields = Vec::<FieldRef>::from_type::<Item<T>>(opts.clone())
        .or_else(|_| Vec::<FieldRef>::from_samples(Items(&items), opts))
        .map_err(err)?;
    let batch = serde_arrow::to_record_batch(&fields, &Items(&items)).map_err(err)?;
    let item = batch.column(0).clone();

    // u64 の Vec はコピーせずに Arrow のバッファになる
    let mut cols: Vec<(FieldRef, ArrayRef)> = vec![(
        Arc::new(Field::new("id", DataType::UInt64, false)),
        Arc::new(UInt64Array::from(ids)),
    )];
    match item.as_any().downcast_ref::<StructArray>() {
        Some(s) => cols.extend(s.fields().iter().cloned().zip(s.columns().iter().cloned())),
        None => cols.push((Arc::new(Field::new("value", item.data_type().clone(), true)), item)),
    }
    let (fields, arrays): (Vec<_>, Vec<_>) = cols.into_iter().unzip();
    RecordBatch::try_new(Arc::new(Schema::new(fields)), arrays)
        .map(Some)
        .map_err(|e| Error::Arrow(e.to_string()))
}
