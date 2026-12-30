//! Stable ordering for heterogeneous Blink lists. Keep the standard library's
//! full stable sort in one place, independent of the element and closure types.
//! Small lists and lists already in order need no scratch storage.

use std::cmp::Ordering;

pub trait StableSort<T> {
    fn stable_sort(&mut self)
    where
        T: Ord,
    {
        self.stable_sort_by(T::cmp);
    }

    fn stable_sort_by(&mut self, compare: impl FnMut(&T, &T) -> Ordering);

    fn stable_sort_by_key<K: Ord>(&mut self, mut key: impl FnMut(&T) -> K) {
        self.stable_sort_by(|a, b| key(a).cmp(&key(b)));
    }
}

impl<T> StableSort<T> for [T] {
    fn stable_sort_by(&mut self, mut compare: impl FnMut(&T, &T) -> Ordering) {
        let Some(first) = (1..self.len()).find(|&i| compare(&self[i], &self[i - 1]).is_lt()) else {
            return;
        };

        // Like slice::sort_by, use insertion sort on short inputs. Move only
        // across strictly greater predecessors so equal elements keep their order.
        if self.len() <= 20 {
            for i in first..self.len() {
                let mut j = i;
                while j > 0 && compare(&self[j], &self[j - 1]).is_lt() {
                    self.swap(j, j - 1);
                    j -= 1;
                }
            }
            return;
        }

        let mut order = sorted_indices(self.len(), &mut |a, b| compare(&self[a], &self[b]));
        // order[dst] names the original source. Follow each cycle once,
        // marking a position fixed as soon as it holds its final value.
        for start in 0..self.len() {
            let mut dst = start;
            while order[dst] != start {
                let src = order[dst];
                self.swap(dst, src);
                order[dst] = dst;
                dst = src;
            }
            order[dst] = dst;
        }
    }
}

#[inline(never)]
fn sorted_indices(len: usize, compare: &mut dyn FnMut(usize, usize) -> Ordering) -> Vec<usize> {
    let mut order: Vec<_> = (0..len).collect();
    order.sort_by(|&a, &b| compare(a, b));
    order
}
