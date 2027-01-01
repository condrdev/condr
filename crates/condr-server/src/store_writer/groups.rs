//! The rows of the group chats (ADR 0120).

use crate::server::StoredGroup;
use condr_core::PaneId;
use condr_core::group::{GroupEntry, GroupRecord};
use condr_core::protocol::{
    decode_group_entry, decode_group_record, encode_group_entry, encode_group_record,
};
use rusqlite::{Connection, Transaction, params};
use std::collections::BTreeMap;

pub(super) fn read(connection: &Connection) -> rusqlite::Result<BTreeMap<PaneId, StoredGroup>> {
    let mut groups: BTreeMap<PaneId, StoredGroup> = BTreeMap::new();
    let pane = |id: i64| PaneId::from_u64(id as u64);
    let mut records = connection.prepare("SELECT pane, record FROM groups")?;
    let rows = records.query_map([], |row| Ok((row.get(0)?, row.get::<_, Vec<u8>>(1)?)))?;
    for row in rows {
        let (id, record) = row?;
        let group = groups.entry(pane(id)).or_default();
        match decode_group_record(&record) {
            Ok(record) => group.record = Some(record),
            Err(error) => tracing::error!("cannot read group chat {id}: {error}"),
        }
    }
    let mut entries = connection.prepare("SELECT pane, entry FROM group_entries ORDER BY id")?;
    let rows = entries.query_map([], |row| Ok((row.get(0)?, row.get::<_, Vec<u8>>(1)?)))?;
    for row in rows {
        let (id, entry) = row?;
        match decode_group_entry(&entry) {
            Ok(entry) => groups.entry(pane(id)).or_default().entries.push(entry),
            Err(error) => tracing::error!("skipped an entry of group chat {id}: {error}"),
        }
    }
    Ok(groups)
}

pub(super) fn write(
    transaction: &Transaction,
    pane: PaneId,
    record: &GroupRecord,
) -> rusqlite::Result<()> {
    transaction.execute(
        "INSERT OR REPLACE INTO groups (pane, record) VALUES (?1, ?2)",
        params![pane.as_u64() as i64, encode_group_record(record)],
    )?;
    Ok(())
}

pub(super) fn write_entry(
    transaction: &Transaction,
    pane: PaneId,
    entry: &GroupEntry,
) -> rusqlite::Result<()> {
    transaction.execute(
        "INSERT OR REPLACE INTO group_entries (pane, id, entry) VALUES (?1, ?2, ?3)",
        params![
            pane.as_u64() as i64,
            entry.id as i64,
            encode_group_entry(entry)
        ],
    )?;
    Ok(())
}

pub(super) fn forget(transaction: &Transaction, pane: PaneId) -> rusqlite::Result<()> {
    let pane = pane.as_u64() as i64;
    transaction.execute("DELETE FROM groups WHERE pane = ?1", [pane])?;
    transaction.execute("DELETE FROM group_entries WHERE pane = ?1", [pane])?;
    Ok(())
}
