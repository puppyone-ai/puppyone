//! Wired board artwork, in the 960 × 848 coordinate system of the design.
//! Measure each stroke once. Both its reveal and the two travelling lights
//! follow distance along the curve, so they never cut across a bend.
use std::{
    f32::consts::{FRAC_PI_2, TAU},
    sync::LazyLock,
};

pub(super) type XY = [f32; 2];

pub(super) struct Stroke {
    pub points: Vec<XY>,
    distances: Vec<f32>,
}

impl Stroke {
    fn new(points: Vec<XY>) -> Self {
        let mut distances = vec![0.];
        for pair in points.windows(2) {
            let [[x, y], [u, v]] = [pair[0], pair[1]];
            distances.push(distances.last().unwrap() + (x - u).hypot(y - v));
        }
        Self { points, distances }
    }

    pub fn length(&self) -> f32 {
        *self.distances.last().unwrap()
    }

    /// Index of the next vertex and exact endpoint of the visible segment.
    pub fn at(&self, distance: f32) -> (usize, XY) {
        let d = distance.clamp(0., self.length());
        let i = self.distances.partition_point(|n| *n < d).max(1);
        let [a, b] = [self.distances[i - 1], self.distances[i]];
        let t = (d - a) / (b - a);
        let [x, y] = self.points[i - 1];
        let [u, v] = self.points[i];
        (i, [x + (u - x) * t, y + (v - y) * t])
    }

    fn cubic(a: XY, b: XY, c: XY, d: XY) -> Self {
        Self::new(
            (0..=128)
                .map(|i| {
                    let t = i as f32 / 128.;
                    let s = 1. - t;
                    std::array::from_fn(|k| {
                        a[k] * s * s * s
                            + 3. * b[k] * s * s * t
                            + 3. * c[k] * s * t * t
                            + d[k] * t * t * t
                    })
                })
                .collect(),
        )
    }
}

#[derive(Clone, Copy)]
struct Device {
    left: f32,
    top: f32,
    scale: f32,
}

impl Device {
    fn path(self, points: impl IntoIterator<Item = XY>) -> Stroke {
        Stroke::new(
            points
                .into_iter()
                .map(|[x, y]| [self.left + x * self.scale, self.top + y * self.scale])
                .collect(),
        )
    }

    fn circle(self, x: f32, y: f32, r: f32) -> Stroke {
        self.path((0..=32).map(|n| {
            let a = TAU * n as f32 / 32.;
            [x + r * a.cos(), y + r * a.sin()]
        }))
    }

    fn rect(self, x: f32, y: f32, w: f32, h: f32, r: f32) -> Stroke {
        // SVG rounded rectangles start at the left edge of the top straight.
        let start = [x + r, y];
        let mut points = vec![start];
        for (i, [cx, cy]) in [
            [x + w - r, y + r],
            [x + w - r, y + h - r],
            [x + r, y + h - r],
            [x + r, y + r],
        ]
        .into_iter()
        .enumerate()
        {
            for n in 0..=12 {
                let t = (i as f32 - 1. + n as f32 / 12.) * FRAC_PI_2;
                let p = [cx + r * t.cos(), cy + r * t.sin()];
                if points.last() != Some(&p) {
                    points.push(p);
                }
            }
        }
        *points.last_mut().unwrap() = start;
        self.path(points)
    }
}

pub(super) struct DeviceArt {
    pub delay: f32,
    pub paths: Vec<Stroke>,
}

pub(super) static DEVICES: LazyLock<[DeviceArt; 4]> = LazyLock::new(|| {
    let mac = Device {
        left: 250.,
        top: 250.,
        scale: 150. / 100.,
    };
    let cube = Device {
        left: 625.,
        top: 96.,
        scale: 150. / 110.,
    };
    let laptop = Device {
        left: 590.,
        top: 520.,
        scale: 230. / 150.,
    };
    let phone = Device {
        left: 300.,
        top: 600.,
        scale: 64. / 60.,
    };
    [
        DeviceArt {
            delay: 0.,
            paths: vec![
                mac.rect(10., 4., 80., 96., 7.),
                mac.rect(20., 14., 60., 46., 4.),
                mac.path([[54., 78.], [78., 78.]]),
                mac.circle(22., 80., 1.5),
                mac.path([[16., 100.], [13., 114.], [87., 114.], [84., 100.]]),
            ],
        },
        DeviceArt {
            delay: 0.35,
            paths: vec![
                cube.path([
                    [55., 6.],
                    [102., 32.],
                    [102., 88.],
                    [55., 114.],
                    [8., 88.],
                    [8., 32.],
                    [55., 6.],
                ]),
                cube.path([[8., 32.], [55., 58.], [102., 32.]]),
                cube.path([[55., 58.], [55., 114.]]),
                cube.circle(80., 70., 1.8),
            ],
        },
        DeviceArt {
            delay: 0.6,
            paths: vec![
                laptop.rect(25., 6., 100., 66., 4.),
                laptop.rect(32., 13., 86., 52., 1.5),
                laptop.path([[10., 74.], [140., 74.], [132., 90.], [18., 90.], [10., 74.]]),
                laptop.path([[64., 82.], [86., 82.]]),
            ],
        },
        DeviceArt {
            delay: 0.85,
            paths: vec![
                phone.rect(6., 4., 48., 102., 10.),
                phone.rect(11., 9., 38., 92., 6.),
                phone.rect(24., 13., 12., 4., 2.),
            ],
        },
    ]
});

pub(super) static CABLES: LazyLock<[Stroke; 5]> = LazyLock::new(|| {
    [
        Stroke::cubic([400., 318.], [520., 318.], [530., 216.], [636., 216.]),
        Stroke::cubic([330., 430.], [330., 560.], [470., 612.], [612., 612.]),
        Stroke::cubic([300., 430.], [300., 520.], [332., 520.], [332., 598.]),
        Stroke::cubic([700., 251.], [700., 380.], [705., 400.], [705., 520.]),
        Stroke::cubic([250., 330.], [175., 330.], [150., 440.], [150., 556.]),
    ]
});

pub(super) static SLOT: LazyLock<Stroke> = LazyLock::new(|| {
    Device {
        left: 0.,
        top: 0.,
        scale: 1.,
    }
    .rect(90., 556., 120., 88., 8.)
});
