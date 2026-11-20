//! Point cloud files: a synthetic LAS round trip (coordinates to the millimetre, colours,
//! intensities), a LAS 1.4 record of format 7 built by hand, compressed LAZ refused, damaged
//! files read safely, and PTS / XYZ text.

use cadaddy_doc::pointcloud::Cloud;
use cadaddy_io::pointcloud_io::{read, read_las, write_las};

fn synthetic(n: usize) -> Cloud {
    let mut c = Cloud::default();
    for i in 0..n {
        let f = i as f32;
        c.points.push([1000.0 + f * 0.25, 2000.0 - f * 0.5, 10.0 + (f * 0.1).sin()]);
        c.colors.push([(i % 256) as u8, ((i * 7) % 256) as u8, ((i * 13) % 256) as u8]);
        c.intensity.push((i * 37 % 65536) as u16);
    }
    c
}

#[test]
fn a_synthetic_las_round_trips() {
    let c = synthetic(1000);
    let bytes = write_las(&c);
    assert_eq!(&bytes[..4], b"LASF");
    assert_eq!(bytes.len(), 227 + 1000 * 26);
    let back = read_las(&bytes).unwrap();
    assert_eq!(back.points.len(), 1000);
    for (a, b) in c.points.iter().zip(&back.points) {
        for k in 0..3 {
            assert!((a[k] - b[k]).abs() < 0.0011, "{a:?} vs {b:?}");
        }
    }
    assert_eq!(back.colors, c.colors);
    assert_eq!(back.intensity, c.intensity);
    // By name too.
    assert_eq!(read(&bytes, "scan.las").unwrap().points.len(), 1000);
}

/// A LAS 1.4 file with one point of format 7 (x, y, z, intensity, … RGB at byte 30).
fn las14_format7() -> Vec<u8> {
    let mut h = vec![0u8; 375];
    h[..4].copy_from_slice(b"LASF");
    h[24] = 1;
    h[25] = 4;
    h[94..96].copy_from_slice(&375u16.to_le_bytes());
    h[96..100].copy_from_slice(&375u32.to_le_bytes());
    h[104] = 7;
    h[105..107].copy_from_slice(&36u16.to_le_bytes());
    // Legacy count 0: the 64-bit count at 247 holds it.
    h[247..255].copy_from_slice(&1u64.to_le_bytes());
    for at in [131usize, 139, 147] {
        h[at..at + 8].copy_from_slice(&0.01f64.to_le_bytes());
    }
    h[155..163].copy_from_slice(&500.0f64.to_le_bytes());
    let mut rec = vec![0u8; 36];
    rec[0..4].copy_from_slice(&150i32.to_le_bytes());
    rec[4..8].copy_from_slice(&(-200i32).to_le_bytes());
    rec[8..12].copy_from_slice(&300i32.to_le_bytes());
    rec[12..14].copy_from_slice(&999u16.to_le_bytes());
    rec[30..32].copy_from_slice(&(255u16 << 8).to_le_bytes());
    rec[32..34].copy_from_slice(&(128u16 << 8).to_le_bytes());
    rec[34..36].copy_from_slice(&0u16.to_le_bytes());
    h.extend(rec);
    h
}

#[test]
fn las_1_4_format_7_laz_and_damage() {
    let c = read_las(&las14_format7()).unwrap();
    assert_eq!(c.points, [[501.5, -2.0, 3.0]]);
    assert_eq!(c.intensity, [999]);
    assert_eq!(c.colors, [[255, 128, 0]]);

    let mut laz = las14_format7();
    laz[104] |= 0x80;
    assert!(read_las(&laz).unwrap_err().contains("LAZ"));
    assert!(read(b"anything", "scan.laz").is_err());

    // A file cut short reads the points it holds; garbage is refused.
    let mut short = write_las(&synthetic(10));
    short.truncate(227 + 26 * 4 + 5);
    assert_eq!(read_las(&short).unwrap().points.len(), 4);
    assert!(read_las(b"LASF").is_err());
    assert!(read_las(b"not a las").is_err());
    let mut bad_format = las14_format7();
    bad_format[104] = 42;
    assert!(read_las(&bad_format).is_err());
}

#[test]
fn pts_and_xyz_text() {
    let pts = "3\n1 2 3 100 255 0 0\n4 5 6 -2048 0 255 0\n7 8 9 2047 0 0 255\n";
    let c = read(pts.as_bytes(), "scan.pts").unwrap();
    assert_eq!(c.points.len(), 3);
    assert_eq!(c.colors[1], [0, 255, 0]);
    assert_eq!(c.intensity[1], 0);
    let xyz = "# a comment\n1,2,3\n4,5,6\n\n7\t8\t9\n";
    let c = read(xyz.as_bytes(), "scan.xyz").unwrap();
    assert_eq!(c.points, [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]]);
    assert!(c.colors.is_empty() && c.intensity.is_empty());
    assert!(read(b"nothing here", "scan.xyz").is_err());
    assert!(read(b"x", "scan.e57").is_err());
}

/// A LAS 1.2 file of point format 0 at `offset` with `scale`, its header claiming `claimed`.
fn las_at(offset: [f64; 3], scale: f64, ints: &[[i32; 3]], claimed: u32) -> Vec<u8> {
    let mut h = vec![0u8; 227];
    h[..4].copy_from_slice(b"LASF");
    h[24] = 1;
    h[25] = 2;
    h[94..96].copy_from_slice(&227u16.to_le_bytes());
    h[96..100].copy_from_slice(&227u32.to_le_bytes());
    h[105..107].copy_from_slice(&20u16.to_le_bytes());
    h[107..111].copy_from_slice(&claimed.to_le_bytes());
    for at in [131usize, 139, 147] {
        h[at..at + 8].copy_from_slice(&scale.to_le_bytes());
    }
    for (k, at) in [155usize, 163, 171].iter().enumerate() {
        h[*at..*at + 8].copy_from_slice(&offset[k].to_le_bytes());
    }
    for p in ints {
        for v in p {
            h.extend_from_slice(&v.to_le_bytes());
        }
        h.extend_from_slice(&[0u8; 8]);
    }
    h
}

/// Survey precision: points at (2 000 000, 600 000, 300) + millimetres read back within a
/// millimetre (an `f32` there steps by 0.125), written and read again the same.
#[test]
fn a_georeferenced_las_keeps_every_millimetre() {
    let (offset, scale) = ([2_000_000.0, 600_000.0, 300.0], 0.001);
    let ints: Vec<[i32; 3]> = (0..1000).map(|i| [i * 1237 + 1, (i * 7919) % 400_000 + 3, (i * 31) % 20_000 + 7]).collect();
    let truth: Vec<[f64; 3]> = ints.iter().map(|p| [0, 1, 2].map(|k| offset[k] + f64::from(p[k]) * scale)).collect();
    let c = read_las(&las_at(offset, scale, &ints, 1000)).unwrap();
    assert_eq!(c.points.len(), 1000);
    let check = |c: &Cloud| {
        for (i, t) in truth.iter().enumerate() {
            let p = c.point(i).unwrap();
            assert!((p.x - t[0]).abs() < 1e-3 && (p.y - t[1]).abs() < 1e-3 && (p.z - t[2]).abs() < 1e-3, "{i}: {p:?} vs {t:?}");
        }
    };
    check(&c);
    let [lo, hi] = c.build().bounds();
    assert!((lo.x - 2_000_000.001).abs() < 1e-3 && (hi.x - (2_000_000.0 + 999.0 * 1.237 + 0.001)).abs() < 1e-3, "{lo:?} {hi:?}");
    // Written and read again.
    let c = read_las(&las_at(offset, scale, &ints, 1000)).unwrap();
    check(&read_las(&write_las(&c)).unwrap());
    // Text at site coordinates too.
    let xyz: String = truth.iter().map(|t| format!("{:.3} {:.3} {:.3}\n", t[0], t[1], t[2])).collect();
    check(&read(xyz.as_bytes(), "site.xyz").unwrap());
}

/// What the file holds beyond what was read is counted: a header claiming more than the
/// 50 M point limit, a file cut short; a whole file isn't truncated.
#[test]
fn points_in_the_file_are_counted() {
    let claimed = u32::try_from(cadaddy_io::pointcloud_io::MAX_POINTS + 5).unwrap();
    let ints = [[1, 2, 3], [4, 5, 6]];
    let c = read_las(&las_at([0.0; 3], 0.01, &ints, claimed)).unwrap();
    assert_eq!((c.points.len(), c.points_in_file(), c.truncated()), (2, 50_000_005, true));
    let c = read_las(&las_at([0.0; 3], 0.01, &ints, 2)).unwrap();
    assert_eq!((c.points.len(), c.points_in_file(), c.truncated()), (2, 2, false));
    let c = read(b"1 2 3\n4 5 6\n", "a.xyz").unwrap();
    assert_eq!((c.points_in_file(), c.truncated()), (2, false));
    // Messages say what to do.
    assert!(read(b"x", "scan.e57").unwrap_err().contains("export the scan as LAS"));
    assert!(read_las(b"not a las file at all").unwrap_err().contains("check it is the scan's LAS export"));
}
