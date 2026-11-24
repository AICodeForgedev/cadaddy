//! IFC seeds for the mutation fuzzers (the `fuzz` example's `ifc` target and the deterministic
//! burst in `tests/suite/dxf/fuzz_smoke.rs`): a small building tagged the way WALLGEN tags it,
//! written by `write_ifc`, and a hand-written IFC in millimetres with extrusions, a placement
//! chain, a comment and a triangulated slab.

#![allow(dead_code)]

use cadaddy_doc::{Common, Drawing, EntityKind, Mesh, MeshFace, MeshKind, RawTag, Space};
use cadaddy_geom::Vec3;

/// The hand-written file (the same one `ifc.rs`'s `extrusions_face_sets_placements_and_units_are_read` reads).
pub const HAND_WRITTEN: &[u8] = b"ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('IFC4'));\nENDSEC;\nDATA;\n\
    #1=IFCSIUNIT(*,.LENGTHUNIT.,.MILLI.,.METRE.);\n#2=IFCUNITASSIGNMENT((#1));\n\
    #3=IFCPROJECT('p',$,'P',$,$,$,$,$,#2);\n\
    #10=IFCCARTESIANPOINT((1000.,2000.,0.));\n#11=IFCAXIS2PLACEMENT3D(#10,$,$);\n#12=IFCLOCALPLACEMENT($,#11);\n\
    #13=IFCCARTESIANPOINT((0.,0.,3000.));\n#14=IFCAXIS2PLACEMENT3D(#13,$,$);\n#15=IFCLOCALPLACEMENT(#12,#14);\n\
    #20=IFCCARTESIANPOINT((0.,0.));\n#21=IFCAXIS2PLACEMENT2D(#20,$);\n\
    #22=IFCRECTANGLEPROFILEDEF(.AREA.,$,#21,4000.,200.);\n#23=IFCDIRECTION((0.,0.,1.));\n\
    #24=IFCEXTRUDEDAREASOLID(#22,$,#23,2500.);\n#25=IFCSHAPEREPRESENTATION($,'Body','SweptSolid',(#24));\n\
    #26=IFCPRODUCTDEFINITIONSHAPE($,$,(#25));\n#27=IFCWALL('w1',$,'Wall /* not a comment */',$,$,#15,#26,$,$);\n\
    /* a comment */\n\
    #30=IFCCARTESIANPOINTLIST3D(((0.,0.,0.),(1000.,0.,0.),(0.,1000.,0.)));\n\
    #31=IFCTRIANGULATEDFACESET(#30,$,.T.,((1,2,3)),$);\n#32=IFCSHAPEREPRESENTATION($,'Body','Tessellation',(#31));\n\
    #33=IFCPRODUCTDEFINITIONSHAPE($,$,(#32));\n#34=IFCSLAB('s1',$,'Slab',$,$,$,#33,$,.FLOOR.);\n\
    ENDSEC;\nEND-ISO-10303-21;\n";

fn boxmesh(lo: Vec3, hi: Vec3) -> Mesh {
    let v = |x: bool, y: bool, z: bool| Vec3::new(if x { hi.x } else { lo.x }, if y { hi.y } else { lo.y }, if z { hi.z } else { lo.z });
    let vertices = vec![
        v(false, false, false),
        v(true, false, false),
        v(true, true, false),
        v(false, true, false),
        v(false, false, true),
        v(true, false, true),
        v(true, true, true),
        v(false, true, true),
    ];
    let f = |a: [u32; 4]| MeshFace { v: a.to_vec(), hidden: 0 };
    Mesh {
        vertices,
        faces: vec![f([0, 3, 2, 1]), f([4, 5, 6, 7]), f([0, 1, 5, 4]), f([1, 2, 6, 5]), f([2, 3, 7, 6]), f([3, 0, 4, 7])],
        kind: MeshKind::Subd,
    }
}

/// A 12 × 10 ft room in inches on two levels: four walls, a floor slab, a ceiling, a door and a
/// window, each a box tagged `CADADDY_WALLGEN <part> <level> <source>` as WALLGEN tags them.
pub fn building() -> Drawing {
    let mut d = Drawing::default();
    d.header.set_i64("INSUNITS", 1);
    let parts: [(&str, &str, [f64; 6]); 9] = [
        ("wall", "Level 1", [0.0, 0.0, 0.0, 144.0, 6.0, 108.0]),
        ("wall", "Level 1", [0.0, 114.0, 0.0, 144.0, 120.0, 108.0]),
        ("wall", "Level 1", [0.0, 0.0, 0.0, 6.0, 120.0, 108.0]),
        ("wall", "Level 1", [138.0, 0.0, 0.0, 144.0, 120.0, 108.0]),
        ("floor", "Level 1", [0.0, 0.0, -6.0, 144.0, 120.0, 0.0]),
        ("ceiling", "Level 1", [6.0, 6.0, 96.0, 138.0, 114.0, 97.0]),
        ("door", "Level 1", [40.0, 0.0, 0.0, 76.0, 6.0, 84.0]),
        ("window", "Level 1", [90.0, 114.0, 36.0, 126.0, 120.0, 84.0]),
        ("wall", "Level 2", [0.0, 0.0, 120.0, 144.0, 6.0, 228.0]),
    ];
    for (part, level, [x0, y0, z0, x1, y1, z1]) in parts {
        let mut xdata = vec![RawTag { code: 1001, value: "CADADDY_WALLGEN".into() }];
        xdata.extend([part, level, "plan"].map(|v| RawTag { code: 1000, value: v.into() }));
        let common = Common { layer: format!("A-{}", part.to_ascii_uppercase()).into(), xdata: xdata.into(), ..Common::default() };
        let _ = d.add(&Space::Model, common, EntityKind::Mesh(boxmesh(Vec3::new(x0, y0, z0), Vec3::new(x1, y1, z1))));
    }
    d
}

/// The seeds: the building as `write_ifc` writes it, and the hand-written file.
pub fn seeds() -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = cadaddy_io::ifc::write_ifc(&building(), "Seed.ifc").into_iter().collect();
    out.push(HAND_WRITTEN.to_vec());
    out
}
