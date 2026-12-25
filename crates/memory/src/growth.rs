//! Finds apps that keep growing.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Growth {
    pub from: u64,
    pub to: u64,
    pub seconds: i64,
}

const MIN_SPAN: i64 = 2 * 3600;
const MIN_SAMPLES: usize = 12;
const MIN_BYTES: u64 = 500 << 20;

fn median(values: &[(i64, u64)]) -> u64 {
    let mut v: Vec<u64> = values.iter().map(|s| s.1).collect();
    v.sort_unstable();
    v.get(v.len() / 2).copied().unwrap_or(0)
}

/// Tells if an app grew steadily: by half and by 500 MB at least, over two hours
/// or more, with each quarter of that time above the one before. An app that
/// went up once and stayed there does not count.
pub fn growth(samples: &[(i64, u64)]) -> Option<Growth> {
    let (first, last) = (samples.first()?, samples.last()?);
    let seconds = last.0 - first.0;
    if seconds < MIN_SPAN || samples.len() < MIN_SAMPLES {
        return None;
    }
    let quarter = samples.len() / 4;
    let q: Vec<u64> = samples.chunks(quarter).take(4).map(median).collect();
    let (from, to) = (q[0], q[3]);
    let step = (to.saturating_sub(from)) / 10;
    let steady = q.windows(2).all(|w| w[1] > w[0] + step);
    (steady && to >= from + MIN_BYTES && to >= from + from / 2).then_some(Growth {
        from,
        to,
        seconds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(f: impl Fn(u64) -> u64) -> Vec<(i64, u64)> {
        (0..180).map(|i| (i as i64 * 60, f(i) << 20)).collect()
    }

    #[test]
    fn a_leak_is_found() {
        let g = growth(&samples(|i| 800 + i * 10 + (i % 7) * 20)).unwrap();
        assert!(g.to > g.from + (900 << 20));
    }

    #[test]
    fn steady_busy_and_one_jump_are_not_leaks() {
        assert_eq!(growth(&samples(|_| 9000)), None);
        assert_eq!(growth(&samples(|i| 2000 + (i % 13) * 150)), None);
        assert_eq!(growth(&samples(|i| if i < 60 { 500 } else { 3000 })), None);
        assert_eq!(growth(&samples(|i| 100 + i)), None);
        assert_eq!(growth(&samples(|i| 800 + i * 10)[..60]), None);
    }
}
