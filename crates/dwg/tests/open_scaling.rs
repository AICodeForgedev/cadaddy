//! Q6858: opening a DWG through the bridge grows with the drawing, not with its square. acadrust's
//! DXF writer scanned every object for each table record without an extension dictionary (block
//! records x objects: a 500k-object drawing opened in 62 s, 12 times the 100k time). A program of
//! its own: it times the conversion.

use std::time::Instant;

use acadrust::objects::{Dictionary, ObjectType};
use acadrust::tables::BlockRecord;

/// A DWG of `n` block records and `n` dictionaries (one block per object, as dimensions and
/// anonymous blocks make in a big plan).
fn dwg(n: usize) -> Vec<u8> {
    let mut doc = acadrust::CadDocument::new();
    for i in 0..n {
        let mut r = BlockRecord::new(format!("B{i}"));
        r.handle = doc.allocate_handle();
        r.block_entity_handle = doc.allocate_handle();
        r.block_end_handle = doc.allocate_handle();
        doc.block_records.add(r).unwrap();
    }
    let mut list = Dictionary::new();
    list.handle = doc.allocate_handle();
    list.owner = doc.header.named_objects_dict_handle;
    for i in 0..n {
        let mut d = Dictionary::new();
        d.handle = doc.allocate_handle();
        d.owner = list.handle;
        list.add_entry(format!("N{i}"), d.handle);
        doc.objects.insert(d.handle, ObjectType::Dictionary(d));
    }
    let (nod, list_handle) = (doc.header.named_objects_dict_handle, list.handle);
    doc.objects.insert(list_handle, ObjectType::Dictionary(list));
    if let Some(ObjectType::Dictionary(d)) = doc.objects.get_mut(&nod) {
        d.add_entry("ACME_NOTES", list_handle);
    }
    acadrust::DwgWriter::write_to_vec(&doc).unwrap()
}

/// The fastest of three conversions of `bytes`, in seconds.
fn open(bytes: &[u8]) -> f64 {
    (0..3)
        .map(|_| {
            let t = Instant::now();
            let (dxf, _) = cadaddy_dwg::dwg_to_dxf_noted(bytes, cadaddy_dwg::Limits::DEFAULT).unwrap();
            assert!(!dxf.is_empty());
            t.elapsed().as_secs_f64()
        })
        .fold(f64::INFINITY, f64::min)
}

#[test]
fn opening_grows_with_the_drawing_not_its_square() {
    let (small, big) = (dwg(3_000), dwg(12_000));
    let (a, b) = (open(&small), open(&big));
    // Four times the records and objects: about 4x when linear, 16x when records x objects. A
    // floor keeps timer noise on a fast small run from failing it.
    let ratio = b / a.max(0.02);
    assert!(ratio < 8.0, "4x the drawing took {ratio:.1}x the time ({a:.3} s, then {b:.3} s)");
}
