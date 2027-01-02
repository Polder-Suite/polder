//! The order of items in a status, as numbers with room between them.

/// The room left between neighbours.
const STEP: i64 = 1 << 32;

/// A rank between two neighbours, either of which may be absent. `None` means
/// there is no room left, and the column must be numbered again with [`spread`].
pub(crate) fn between(before: Option<i64>, after: Option<i64>) -> Option<i64> {
    match (before, after) {
        (None, None) => Some(0),
        (Some(before), None) => before.checked_add(STEP),
        (None, Some(after)) => after.checked_sub(STEP),
        (Some(before), Some(after)) => {
            let room = after.checked_sub(before)?;
            (room > 1).then(|| before + room / 2)
        }
    }
}

/// New ranks for a whole column, in order.
pub(crate) fn spread(count: usize) -> Vec<i64> {
    (0..count as i64).map(|index| index * STEP).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rank_lies_between_its_neighbours() {
        assert_eq!(between(None, None), Some(0));
        assert!(between(Some(5), None).unwrap() > 5);
        assert!(between(None, Some(5)).unwrap() < 5);
        assert_eq!(between(Some(1), Some(3)), Some(2));
        assert_eq!(between(Some(-3), Some(0)), Some(-2));
    }

    #[test]
    fn says_when_there_is_no_room() {
        assert_eq!(between(Some(1), Some(2)), None);
        assert_eq!(between(Some(i64::MAX - 1), None), None);
        assert_eq!(between(None, Some(i64::MIN + 1)), None);
    }

    #[test]
    fn stays_exact_after_many_moves_into_one_gap() {
        // The column as (name, rank). Every new one goes right after the first.
        let mut column: Vec<(u32, i64)> = vec![(0, 0), (1, STEP)];
        for name in 2..1000 {
            match between(Some(column[0].1), Some(column[1].1)) {
                Some(rank) => column.insert(1, (name, rank)),
                None => {
                    column.insert(1, (name, 0));
                    let ranks = spread(column.len());
                    for (entry, rank) in column.iter_mut().zip(ranks) {
                        entry.1 = rank;
                    }
                }
            }
        }
        assert!(column.windows(2).all(|pair| pair[0].1 < pair[1].1));
        let names: Vec<u32> = column.iter().map(|(name, _)| *name).collect();
        let mut expected: Vec<u32> = (2..1000).rev().collect();
        expected.insert(0, 0);
        expected.push(1);
        assert_eq!(names, expected);
    }
}
