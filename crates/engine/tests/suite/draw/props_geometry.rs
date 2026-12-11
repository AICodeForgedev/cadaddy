//! Q6990: `properties.set` on an object's geometry. A polyface mesh's vertices and faces, given
//! whole (`geometry`, as `properties.get` shows it) or by field name, change and survive a save and
//! reopen. A property none of the objects takes is refused by name and changes nothing (it was
//! answered `changed: 1` while the mesh kept its old vertices).

use cadaddy_doc::{Common, Drawing, EntityKind, Handle, Mesh, MeshFace, MeshKind, Space};
use cadaddy_engine::Session;
use cadaddy_geom::Vec3;
use serde_json::{Value, json};

/// A flat polyface grid of `nx` x `ny` vertices, one quad face per cell.
fn grid(nx: u32, ny: u32, z: f64) -> Mesh {
    let mut m = Mesh { kind: MeshKind::Polyface, ..Mesh::default() };
    for j in 0..ny {
        for i in 0..nx {
            m.vertices.push(Vec3::new(f64::from(i) * 10.0, f64::from(j) * 10.0, z));
        }
    }
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let a = j * nx + i;
            m.faces.push(MeshFace { v: vec![a, a + 1, a + nx + 1, a + nx], hidden: 0 });
        }
    }
    m
}

/// A session holding one 24-vertex polyface mesh (6 x 4) and a line: (session, mesh, line).
fn session() -> (Session, String, String) {
    let mut s = Session::new();
    let m = s.doc_mut().unwrap().add(&Space::Model, Common::default(), EntityKind::Mesh(grid(6, 4, 0.0))).unwrap();
    let l = s.execute("line", &json!({"points": [[0, 0], [10, 0]]})).unwrap();
    let l = l.get("handle").or_else(|| l["handles"].get(0)).and_then(Value::as_str).unwrap().to_string();
    (s, m.hex(), l)
}

fn mesh(d: &Drawing, h: &str) -> Mesh {
    match &d.entity(Handle::parse_hex(h).unwrap()).unwrap().kind {
        EntityKind::Mesh(m) => m.clone(),
        k => panic!("{h} is not a mesh: {}", k.type_name()),
    }
}

fn geometry_of(m: &Mesh) -> Value {
    json!({"type": "mesh", "kind": {"type": "polyface"}, "vertices": m.vertices, "faces": m.faces})
}

fn cdy_bytes(d: &Drawing) -> Vec<u8> {
    match cadaddy_io::cdy::save(d, None, &|| None).unwrap().0 {
        cadaddy_io::cdy::Output::Full(b) => b,
        cadaddy_io::cdy::Output::Append { .. } => panic!("a first save is a whole file"),
    }
}

#[test]
fn a_meshs_whole_geometry_is_set_and_survives_save_and_reopen() {
    let (mut s, h, _) = session();
    let before = cdy_bytes(s.doc().unwrap());
    let big = grid(8, 6, 3.0);
    assert_eq!((mesh(s.doc().unwrap(), &h).vertices.len(), big.vertices.len()), (24, 48));
    let r = s.execute("properties.set", &json!({"handles": [h], "geometry": geometry_of(&big)})).unwrap();
    assert_eq!(r["changed"], json!(1), "{r}");
    assert_eq!(mesh(s.doc().unwrap(), &h), big, "the mesh is the one given");
    // properties.get shows the new geometry.
    let g = s.execute("properties.get", &json!({"handles": [h]})).unwrap();
    let shown = g.get(0).or_else(|| g["objects"].get(0)).or(Some(&g)).and_then(|o| o["geometry"]["vertices"].as_array()).map(Vec::len);
    assert_eq!(shown, Some(48), "{g}");
    // Saved (.cdy) and opened again, the mesh is the new one; the file is not the one before.
    let after = cdy_bytes(s.doc().unwrap());
    assert_ne!(after, before, "the saved file changed");
    let back = cadaddy_io::read(&after, "m.cdy").unwrap();
    assert_eq!(mesh(&back, &h), big, "the .cdy reopens with the new mesh");
    // And through DXF: the vertex and face counts come back.
    let dxf = cadaddy_io::write(s.doc().unwrap(), "m.dxf").unwrap();
    let back = cadaddy_io::read(&dxf, "m.dxf").unwrap();
    let meshes: Vec<(usize, usize)> = back
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Mesh(m) => Some((m.vertices.len(), m.faces.len())),
            _ => None,
        })
        .collect();
    assert_eq!(meshes, vec![(48, big.faces.len())], "the DXF reopens with the new mesh");
    // One undo takes it back.
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(mesh(s.doc().unwrap(), &h).vertices.len(), 24);
}

#[test]
fn a_meshs_vertices_and_faces_are_set_by_name_or_as_part_of_its_geometry() {
    let (mut s, h, _) = session();
    let big = grid(8, 6, 0.0);
    // By field name, beside the other properties.
    let r = s.execute("properties.set", &json!({"handles": [h], "vertices": big.vertices, "faces": big.faces, "color": 1})).unwrap();
    assert_eq!(r["changed"], json!(1), "{r}");
    let m = mesh(s.doc().unwrap(), &h);
    assert_eq!((m.vertices.len(), m.faces.len(), m.kind), (48, 35, MeshKind::Polyface));
    // Part of the geometry: only the vertices move (the faces stay).
    let lifted: Vec<Vec3> = big.vertices.iter().map(|v| Vec3::new(v.x, v.y, 5.0)).collect();
    s.execute("properties.set", &json!({"handles": [h], "geometry": {"vertices": lifted}})).unwrap();
    let m = mesh(s.doc().unwrap(), &h);
    assert!(m.vertices.iter().all(|v| v.z == 5.0) && m.faces == big.faces, "{m:?}");
}

#[test]
fn a_property_no_object_takes_is_refused_by_name_and_nothing_changes() {
    let (mut s, h, l) = session();
    let undo = s.state().unwrap().undo.len();
    let before = s.doc().unwrap().model.clone();
    for (p, named) in [
        (json!({"handles": [h], "radius": 4}), "`radius`"),
        (json!({"handles": [l], "vertices": [[0, 0, 0]]}), "`vertices`"),
        (json!({"handles": [h, l], "nosuchproperty": 1, "color": 2}), "`nosuchproperty`"),
        (json!({"handles": [h], "geometry": {"nosuchfield": 1}}), "nosuchfield"),
        // A face naming a vertex the mesh doesn't have.
        (json!({"handles": [h], "geometry": {"faces": [{"v": [0, 1, 99]}]}}), "face 0"),
        // The type stays.
        (json!({"handles": [l], "geometry": {"type": "circle", "center": {"x": 0, "y": 0, "z": 0}, "radius": 1}}), "keeps its type"),
        (json!({"handles": [h], "geometry": 5}), "`geometry`"),
    ] {
        let e = s.execute("properties.set", &p).unwrap_err().to_string();
        assert!(e.contains(named), "{p}: {e}");
        assert_eq!(s.doc().unwrap().model, before, "{p}: nothing changed");
    }
    assert_eq!(s.state().unwrap().undo.len(), undo, "no undo step for a refused call");
    // The same refusal from a script's set_entity.
    let r = s.execute("rhai", &json!({"code": format!(r#"set_entity("{h}", #{{ radius: 4.0 }})"#)})).unwrap();
    assert!(r["error"].to_string().contains("`radius`"), "{r}");
    assert_eq!(s.doc().unwrap().model, before);
}

#[test]
fn changed_counts_the_objects_that_take_a_property() {
    let (mut s, h, l) = session();
    let c = s.execute("circle", &json!({"center": [0, 0], "radius": 1})).unwrap();
    let c = c.get("handle").or_else(|| c["handles"].get(0)).and_then(Value::as_str).unwrap().to_string();
    // A radius: the circle takes it, the line and the mesh don't.
    let r = s.execute("properties.set", &json!({"handles": [h, l, c], "radius": 3})).unwrap();
    assert_eq!(r["changed"], json!(1), "{r}");
    // A colour: every one of them.
    let r = s.execute("properties.set", &json!({"handles": [h, l, c], "color": 3})).unwrap();
    assert_eq!(r["changed"], json!(3), "{r}");
    let d = s.doc().unwrap();
    assert!([&h, &l, &c].iter().all(|x| d.entity(Handle::parse_hex(x).unwrap()).unwrap().common.color == cadaddy_doc::color::Color::Index(3)));
}
