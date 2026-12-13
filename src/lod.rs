use vello_common::kurbo::{BezPath, PathEl, Point};

const LEVELS: [f64; 3] = [0.5, 1., 2.];
const EPS_PX: f64 = 1. / 64.;

pub struct Lod {
    original: BezPath,
    levels: [BezPath; LEVELS.len()],
}

impl Lod {
    pub fn new(path: &BezPath) -> Self {
        let mut lod = Self {
            original: path.clone(),
            levels: std::array::from_fn(|_| BezPath::new()),
        };
        let Some((&PathEl::MoveTo(start), rest)) = path.elements().split_first() else {
            return lod;
        };
        // Only a single open centerline is eligible. Never collapse a closed ring.
        if rest.is_empty()
            || rest
                .iter()
                .any(|el| matches!(el, PathEl::MoveTo(_) | PathEl::ClosePath))
        {
            return lod;
        }
        for p in &mut lod.levels {
            p.move_to(start);
        }
        build(start, rest, &mut lod.levels, 0);
        lod
    }
    pub fn path(&self, z: f64) -> &BezPath {
        for (&limit, path) in LEVELS.iter().zip(&self.levels) {
            if z.abs() <= limit && !path.elements().is_empty() {
                return path;
            }
        }
        &self.original
    }
}

fn end(e: PathEl) -> Point {
    match e {
        PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) | PathEl::MoveTo(p) => {
            p
        }
        PathEl::ClosePath => unreachable!(),
    }
}

// Convex hull containment bounds the whole curve, including between nodes.
// Reject folds so a reversal cannot lose its join. Stop on the first violation.
fn error2(a: Point, b: Point, els: &[PathEl], eps: f64) -> f64 {
    let v = b - a;
    let vv = v.hypot2();
    if vv <= 0. {
        return f64::INFINITY;
    }
    let bound = eps * eps * vv;
    let mut worst: f64 = 0.;
    let mut last = 0.;
    let mut accept = |p: Point| {
        let u = p - a;
        let dot = u.dot(v);
        if dot < last || dot > vv {
            return false;
        }
        last = dot;
        let cross = u.cross(v);
        worst = worst.max(cross * cross);
        worst <= bound
    };
    for &e in els {
        let ok = match e {
            PathEl::LineTo(p) => accept(p),
            PathEl::QuadTo(q, p) => accept(q) && accept(p),
            PathEl::CurveTo(q, r, p) => accept(q) && accept(r) && accept(p),
            _ => false,
        };
        if !ok {
            return f64::INFINITY;
        }
    }
    worst / vv
}

// A level stops descending as soon as the complete source interval fits.
// Each child is compared with the original controls, never a coarser level.
fn build(a: Point, els: &[PathEl], dst: &mut [BezPath], mut i: usize) {
    let b = end(els[els.len() - 1]);
    let d2 = error2(a, b, els, EPS_PX / LEVELS[i]);
    while i < dst.len() && d2 <= (EPS_PX / LEVELS[i]).powi(2) {
        dst[i].line_to(b);
        i += 1;
    }
    if i == dst.len() {
        return;
    }
    if els.len() == 1 {
        for out in &mut dst[i..] {
            out.push(els[0]);
        }
        return;
    }
    let (l, r) = els.split_at(els.len() / 2);
    build(a, l, dst, i);
    build(end(l[l.len() - 1]), r, dst, i);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hierarchy() {
        let mut path = BezPath::new();
        path.move_to((0., 0.));
        path.line_to((1., 0.02));
        path.line_to((2., 0.));
        let lod = Lod::new(&path);
        assert_eq!(lod.path(0.5).elements().len(), 2);
        assert_eq!(lod.path(1.), &path);
        assert_eq!(lod.path(3.), &path);
        path.close_path();
        assert_eq!(Lod::new(&path).path(0.5), &path);
    }
    #[test]
    fn folds_and_curves() {
        let mut path = BezPath::new();
        path.move_to((0., 0.));
        path.curve_to((1., 0.), (-1., 0.), (2., 0.));
        path.curve_to((3., 1.), (4., 0.), (5., 0.));
        assert_eq!(Lod::new(&path).path(0.5), &path);
    }
}
