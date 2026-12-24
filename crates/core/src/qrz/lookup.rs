use super::Callsign;
use crate::adif::{Document, Record, trim};
use std::collections::{BTreeSet, HashMap, HashSet};

/// The ADIF fields a lookup can fill, in the order proposals are listed.
///
/// Two omissions are deliberate: the street address, which does not belong in a log that
/// gets uploaded, and LAT/LON, which GRIDSQUARE already covers.
pub const FIELDS: [&str; 9] =
    ["NAME", "QTH", "STATE", "CNTY", "GRIDSQUARE", "COUNTRY", "DXCC", "CQZ", "ITUZ"];

/// What a QRZ record offers the log, skipping what QRZ did not return.
pub fn mapped_values(found: &Callsign) -> Vec<(&'static str, String)> {
    let value = |field: &str| match field {
        "NAME" => found.full_name(),
        "QTH" => found.get("addr2").map(Into::into),
        "STATE" => found.get("state").map(Into::into),
        "CNTY" => found.county(),
        "GRIDSQUARE" => found.get("grid").map(Into::into),
        "COUNTRY" => found.country().map(Into::into),
        "DXCC" => found.get("dxcc").map(Into::into),
        "CQZ" => found.get("cqzone").map(Into::into),
        "ITUZ" => found.get("ituzone").map(Into::into),
        _ => None,
    };
    FIELDS.iter().filter_map(|field| Some((*field, value(field)?))).collect()
}

/// One cell the lookup would fill. All of them are shown before any is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProposedFill {
    pub row: usize,
    pub field: String,
    pub value: String,
}

fn call(record: &Record) -> String {
    trim(record.get("CALL").unwrap_or_default()).to_uppercase()
}

/// The distinct callsigns in `rows`, uppercase, in row order. One request each.
pub fn callsigns(document: &Document, rows: &BTreeSet<usize>) -> Vec<String> {
    let mut seen = HashSet::new();
    rows.iter()
        .filter_map(|row| document.records.get(*row))
        .map(call)
        .filter(|call| !call.is_empty() && seen.insert(call.clone()))
        .collect()
}

/// What would be written, given what QRZ returned.
///
/// **§6.3 is enforced here.** A field that already has a value is never proposed, so a
/// name corrected by hand is not put back. `fields` narrows the list; `None` means all.
pub fn proposed_fills(
    document: &Document,
    rows: &BTreeSet<usize>,
    results: &HashMap<String, Callsign>,
    fields: Option<&[&str]>,
) -> Vec<ProposedFill> {
    let mut fills = Vec::new();
    for &row in rows {
        let Some(record) = document.records.get(row) else { continue };
        let Some(found) = results.get(&call(record)) else { continue };
        for (field, value) in mapped_values(found) {
            let wanted = fields.is_none_or(|fields| fields.contains(&field));
            if wanted && record.is_blank(field) {
                fills.push(ProposedFill { row, field: field.into(), value });
            }
        }
    }
    fills
}

/// The records after applying `fills`, each placed as if it had been typed into the grid
/// (decision 14). A fill for a row that is gone is ignored.
pub fn records_applying(document: &Document, fills: &[ProposedFill]) -> Vec<Record> {
    let mut working = document.clone();
    for fill in fills {
        if let Some(record) = working.record_with_value(fill.row, &fill.field, &fill.value, None) {
            working.records[fill.row] = record;
        }
    }
    working.records
}
