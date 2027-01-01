//! The orders a run can take, named in `rules.json`, applied to any list.
//!
//! The seeded shuffle is SplitMix64 and Fisher–Yates from the end, `j` in
//! `0..=i`, the generator defined here so a seed's permutation never depends
//! on a library's internals and replays in every Crucible that uses it. The
//! sorts are stable: tests the order cannot tell apart keep their default
//! order.

use crate::rules;

/// SplitMix64, the run's random source.
pub struct SplitMix64(u64);

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in `0..=max`, without modulo bias.
    pub fn below_or_equal(&mut self, max: u64) -> u64 {
        if max == u64::MAX {
            return self.next_u64();
        }
        let range = max + 1;
        // Draws in the last partial block of `range` are refused.
        let limit = u64::MAX - u64::MAX % range;
        loop {
            let draw = self.next_u64();
            if draw < limit {
                return draw % range;
            }
        }
    }
}

/// `items` shuffled by `seed`: Fisher–Yates from the end.
pub fn shuffle<T>(items: &mut [T], seed: u64) {
    let mut random = SplitMix64::new(seed);
    for i in (1..items.len()).rev() {
        let j = usize::try_from(random.below_or_equal(i as u64)).expect("an index fits");
        items.swap(i, j);
    }
}

/// What an order reads of each item.
pub trait Ordered {
    /// The item's size, as its test declares it.
    fn size(&self) -> Option<&str>;
    /// Its last duration, in seconds; an unknown one is 0.
    fn duration(&self) -> f64;
    /// Its defect score from its history (`Rules::defect_score`).
    fn defect_score(&self) -> f64;
}

/// `items` in the order named `by`, one of the rules' `orders`; `seed` is
/// read by `random` alone. A name the rules do not list is refused, naming
/// the ones they do.
pub fn order<T: Ordered>(mut items: Vec<T>, by: &str, seed: u64) -> Result<Vec<T>, String> {
    let rules = rules();
    if !rules.orders.iter().any(|name| name == by) {
        return Err(format!(
            "no order {by:?}: the orders are {}",
            rules.orders.join(", ")
        ));
    }
    match by {
        "default" => Ok(items),
        "reverse" => {
            items.reverse();
            Ok(items)
        }
        "random" => {
            shuffle(&mut items, seed);
            Ok(items)
        }
        "size" => {
            items.sort_by_cached_key(|item| rules.size_rank(item.size()));
            Ok(items)
        }
        "duration" => {
            let mut keyed: Vec<(f64, T)> = items
                .into_iter()
                .map(|item| (item.duration(), item))
                .collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
            Ok(keyed.into_iter().map(|(_, item)| item).collect())
        }
        // The highest score first; a tie runs the shorter first.
        "defects" => {
            let mut keyed: Vec<((f64, f64), T)> = items
                .into_iter()
                .map(|item| ((item.defect_score(), item.duration()), item))
                .collect();
            keyed.sort_by(|a, b| b.0.0.total_cmp(&a.0.0).then(a.0.1.total_cmp(&b.0.1)));
            Ok(keyed.into_iter().map(|(_, item)| item).collect())
        }
        other => Err(format!("the order {other:?} has no code here")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    struct Item {
        name: &'static str,
        size: Option<&'static str>,
        duration: f64,
        score: f64,
    }

    impl Ordered for Item {
        fn size(&self) -> Option<&str> {
            self.size
        }
        fn duration(&self) -> f64 {
            self.duration
        }
        fn defect_score(&self) -> f64 {
            self.score
        }
    }

    fn item(name: &'static str, size: Option<&'static str>, duration: f64, score: f64) -> Item {
        Item {
            name,
            size,
            duration,
            score,
        }
    }

    fn suite() -> Vec<Item> {
        vec![
            item("a", Some("large"), 3.0, 0.0),
            item("b", None, 1.0, 2.5),
            item("c", Some("small"), 2.0, 2.5),
            item("d", Some("medium"), 0.0, 5.0),
        ]
    }

    fn names(items: &[Item]) -> Vec<&str> {
        items.iter().map(|item| item.name).collect()
    }

    #[test]
    fn splitmix64_gives_its_published_sequence() {
        // The reference sequence for seed 1234567 (Vigna's splitmix64.c).
        let mut random = SplitMix64::new(1_234_567);
        assert_eq!(6_457_827_717_110_365_317, random.next_u64());
        assert_eq!(3_203_168_211_198_807_973, random.next_u64());
        assert_eq!(9_817_491_932_198_370_423, random.next_u64());
    }

    #[test]
    fn a_seed_replays_its_permutation_and_another_differs() {
        let shuffled = |seed| {
            let mut items: Vec<u32> = (0..20).collect();
            shuffle(&mut items, seed);
            items
        };
        assert_eq!(shuffled(7), shuffled(7));
        assert_ne!(shuffled(7), shuffled(8));
        assert_ne!((0..20).collect::<Vec<_>>(), shuffled(7));
        let mut sorted = shuffled(7);
        sorted.sort_unstable();
        assert_eq!((0..20).collect::<Vec<_>>(), sorted);
    }

    #[test]
    fn a_bounded_draw_stays_in_its_range() {
        let mut random = SplitMix64::new(9);
        for max in [0, 1, 2, 7, 100] {
            for _ in 0..200 {
                assert!(random.below_or_equal(max) <= max);
            }
        }
    }

    #[test]
    fn each_order_the_rules_name() {
        let by = |name| names(&order(suite(), name, 0).expect("an order")).join("");
        assert_eq!("abcd", by("default"));
        assert_eq!("dcba", by("reverse"));
        assert_eq!("cdab", by("size"));
        assert_eq!("dbca", by("duration"));
        // d scores highest; b and c tie at 2.5 and b is the shorter.
        assert_eq!("dbca", by("defects"));
    }

    #[test]
    fn random_is_the_seeds_shuffle() {
        let mut expected = suite();
        shuffle(&mut expected, 42);
        assert_eq!(expected, order(suite(), "random", 42).expect("an order"));
    }

    #[test]
    fn an_order_the_rules_do_not_name_is_refused() {
        let error = order(suite(), "fastest", 0).expect_err("refused");
        assert_eq!(
            "no order \"fastest\": the orders are default, defects, duration, random, reverse, size",
            error
        );
    }
}
