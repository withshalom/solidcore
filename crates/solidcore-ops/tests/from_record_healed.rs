//! [`Body::from_record_healed`]: an untrusted record whose topology the kernel's healer changes
//! has no record order, so [`Body::from_record`] refuses it; an importer, which needs only the
//! body, takes the healed body.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use solidcore_ops::check::CheckLevel;
use solidcore_ops::{make_box, Body, Error};
use solidcore_record::brep::{Brep as Record, Curve, Curve2, Loop, OrientedEdge, Vertex};

/// The 2 mm box as its record.
fn box_record() -> Record {
    let (r, _) = make_box([0.0, 0.0, 0.0], [2.0, 2.0, 2.0])
        .unwrap()
        .to_record()
        .unwrap();
    r
}

/// A degree-1 pcurve's end points, on its interval.
fn ends(c: &Curve2) -> ([f64; 2], [f64; 2]) {
    let Curve2::Spline { knots, points } = c else {
        panic!("a polynomial pcurve: {c:?}")
    };
    assert_eq!((knots.len(), points.len()), (4, 2), "a line pcurve: {c:?}");
    (points[0], points[1])
}

fn line2(a: [f64; 2], b: [f64; 2], t: [f64; 2]) -> Curve2 {
    Curve2::Spline {
        knots: vec![t[0], t[0], t[1], t[1]],
        points: vec![a, b],
    }
}

/// `r` with its line edge `e` split at the fraction `f` of its interval: a new vertex there, the
/// edge's tail a new edge, each use's pcurve cut at the same fraction; then put in canonical
/// order, which works out the uses again.
fn split_edge(r: &Record, e: usize, f: f64) -> Record {
    let mut r = r.clone();
    let Curve::Line { start, end } = r.edges[e].curve.clone() else {
        panic!("a line edge")
    };
    let [a, b] = r.edges[e].interval;
    let tm = a + f * (b - a);
    let at: [f64; 3] = std::array::from_fn(|i| start[i] + f * (end[i] - start[i]));
    let m = u32::try_from(r.vertices.len()).unwrap();
    r.vertices.push(Vertex {
        point: at,
        tolerance: r.vertices[0].tolerance,
    });
    let second = u32::try_from(r.edges.len()).unwrap();
    let mut tail = r.edges[e].clone();
    tail.interval = [tm, b];
    tail.vertices = [m, r.edges[e].vertices[1]];
    tail.uses.clear();
    r.edges[e].interval = [a, tm];
    r.edges[e].vertices[1] = m;
    r.edges[e].uses.clear();
    r.edges.push(tail);
    let e = u32::try_from(e).unwrap();
    for face in &mut r.faces {
        for l in &mut face.loops {
            let Loop::Edges { edges } = l else { continue };
            let Some(i) = edges.iter().position(|u| u.edge == e) else {
                continue;
            };
            let (p0, p1) = ends(&edges[i].pcurve);
            let pm = [p0[0] + f * (p1[0] - p0[0]), p0[1] + f * (p1[1] - p0[1])];
            let (head, rest) = (line2(p0, pm, [a, tm]), line2(pm, p1, [tm, b]));
            let forward = edges[i].forward;
            edges[i].pcurve = head;
            let tail = OrientedEdge {
                edge: second,
                forward,
                pcurve: rest,
            };
            // the loop runs head then tail along a forward use, tail then head along a reversed one
            edges.insert(if forward { i + 1 } else { i }, tail);
        }
    }
    r.canonical().unwrap().brep
}

/// The box with one edge split 1e-8 mm from its end: an edge far shorter than its tolerance,
/// which the healer removes, so the healed body has the box's 12 edges and 8 vertices, not the
/// record's 13 and 9.
fn box_with_a_short_edge() -> Record {
    let r = box_record();
    let e = r
        .edges
        .iter()
        .position(|e| matches!(e.curve, Curve::Line { .. }))
        .unwrap();
    let Curve::Line { start, end } = r.edges[e].curve.clone() else {
        unreachable!()
    };
    // a box edge runs along one axis: its length is its one coordinate change
    let length: f64 = (0..3).map(|i| (end[i] - start[i]).abs()).sum();
    assert_eq!(length, 2.0);
    let short = split_edge(&r, e, 1.0 - 1e-8 / length);
    assert_eq!((short.edges.len(), short.vertices.len()), (13, 9));
    assert!(
        short.edges.iter().all(|e| 1e-8 < e.tolerance),
        "the short edge is shorter than its tolerance"
    );
    short.validate_built().unwrap();
    short
}

#[test]
fn a_record_the_healer_changes_is_refused_with_an_order_and_built_healed_without_one() {
    let r = box_with_a_short_edge();
    // trusted, the record is built as it is (no healer), its order total
    let (as_is, order) = Body::from_record(&r, true).unwrap();
    assert_eq!(as_is.counts().unwrap(), [6, 13, 9]);
    assert_eq!(order.edges.len(), 13);
    // untrusted, the healer changes the topology: no order, refused where one is asked for
    match Body::from_record(&r, false) {
        Err(Error::Unsupported(w)) => assert!(w.contains("healer"), "{w}"),
        Err(e) => panic!("refused for another reason: {e}"),
        Ok(_) => panic!("an order after the healer changed the topology"),
    }
    // and built as its healed body where only the body is asked for
    let healed = Body::from_record_healed(&r).unwrap();
    assert_eq!(
        healed.counts().unwrap(),
        [6, 12, 8],
        "the healer removed the short edge and its vertex"
    );
    let report = healed.check(CheckLevel::All).unwrap();
    assert!(report.is_valid(), "{report}");
    let v = healed.volume(1e-9).unwrap();
    assert!((v - 8.0).abs() <= 1e-9 * 8.0, "volume {v}, not the box's 8");
    // the healed body goes round as a record of its own, with its own total order
    let (back, order) = healed.to_record().unwrap();
    assert_eq!((back.edges.len(), order.edges.len()), (12, 12));
}

#[test]
fn a_record_the_healer_leaves_alone_builds_the_same_body_healed_or_with_its_order() {
    let r = box_record();
    let (ordered, _) = Body::from_record(&r, false).unwrap();
    let healed = Body::from_record_healed(&r).unwrap();
    assert_eq!(healed.counts().unwrap(), ordered.counts().unwrap());
    assert_eq!(healed.to_record().unwrap(), ordered.to_record().unwrap());
    let v = healed.volume(1e-9).unwrap();
    assert!((v - 8.0).abs() <= 1e-9 * 8.0, "volume {v}");
}

#[test]
fn a_record_that_fails_its_validation_is_refused_healed_too() {
    let mut r = box_record();
    r.edges[0].vertices[1] = u32::MAX;
    assert!(matches!(
        Body::from_record_healed(&r),
        Err(Error::Record(_))
    ));
}
