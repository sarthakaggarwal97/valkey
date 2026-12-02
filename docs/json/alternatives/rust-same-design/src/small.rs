//! A vector that keeps its first N elements inline. The command path builds
//! short lists (the order of a write's matches, the steps of a locator, the
//! bytes of one encoded value); kept inline, they cost no allocation.

use std::ops::{Deref, DerefMut};

pub struct Small<T: Copy + Default, const N: usize> {
    len: usize,
    inl: [T; N],
    /// Holds every element once more than N are needed.
    heap: Vec<T>,
    spilled: bool,
}

impl<T: Copy + Default, const N: usize> Small<T, N> {
    #[inline]
    pub fn new() -> Self {
        Small { len: 0, inl: [T::default(); N], heap: Vec::new(), spilled: false }
    }

    #[cold]
    fn spill(&mut self, need: usize) {
        self.heap = Vec::with_capacity(need.max(2 * N));
        self.heap.extend_from_slice(&self.inl[..self.len]);
        self.spilled = true;
    }

    #[inline]
    pub fn push(&mut self, v: T) {
        if !self.spilled {
            if self.len < N {
                self.inl[self.len] = v;
                self.len += 1;
                return;
            }
            self.spill(self.len + 1);
        }
        self.heap.push(v);
    }

    #[inline]
    pub fn pop(&mut self) -> Option<T> {
        if self.spilled {
            self.heap.pop()
        } else if self.len > 0 {
            self.len -= 1;
            Some(self.inl[self.len])
        } else {
            None
        }
    }

    #[inline]
    pub fn truncate(&mut self, n: usize) {
        if self.spilled {
            self.heap.truncate(n);
        } else if n < self.len {
            self.len = n;
        }
    }

    pub fn resize(&mut self, n: usize, v: T) {
        if !self.spilled && n <= N {
            for i in self.len..n {
                self.inl[i] = v;
            }
            self.len = n;
            return;
        }
        if !self.spilled {
            self.spill(n);
        }
        self.heap.resize(n, v);
    }

    pub fn extend_from_slice(&mut self, s: &[T]) {
        if !self.spilled && self.len + s.len() <= N {
            self.inl[self.len..self.len + s.len()].copy_from_slice(s);
            self.len += s.len();
            return;
        }
        if !self.spilled {
            self.spill(self.len + s.len());
        }
        self.heap.extend_from_slice(s);
    }
}

impl<T: Copy + Default, const N: usize> Default for Small<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Copy + Default, const N: usize> Deref for Small<T, N> {
    type Target = [T];
    #[inline]
    fn deref(&self) -> &[T] {
        if self.spilled {
            &self.heap
        } else {
            &self.inl[..self.len]
        }
    }
}

impl<T: Copy + Default, const N: usize> DerefMut for Small<T, N> {
    #[inline]
    fn deref_mut(&mut self) -> &mut [T] {
        if self.spilled {
            &mut self.heap
        } else {
            &mut self.inl[..self.len]
        }
    }
}

pub struct IntoIter<T: Copy + Default, const N: usize> {
    v: Small<T, N>,
    i: usize,
}

impl<T: Copy + Default, const N: usize> Iterator for IntoIter<T, N> {
    type Item = T;
    #[inline]
    fn next(&mut self) -> Option<T> {
        let s: &[T] = &self.v;
        let x = s.get(self.i).copied();
        self.i += 1;
        x
    }
}

impl<T: Copy + Default, const N: usize> IntoIterator for Small<T, N> {
    type Item = T;
    type IntoIter = IntoIter<T, N>;
    fn into_iter(self) -> IntoIter<T, N> {
        IntoIter { v: self, i: 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::Small;

    #[test]
    fn inline_then_heap() {
        let mut v: Small<u32, 4> = Small::new();
        for i in 0..4 {
            v.push(i);
        }
        assert_eq!(&*v, &[0, 1, 2, 3]);
        v.push(4);
        v.extend_from_slice(&[5, 6]);
        assert_eq!(&*v, &[0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(v.pop(), Some(6));
        v.truncate(2);
        assert_eq!(&*v, &[0, 1]);
        let mut w: Small<u8, 4> = Small::new();
        w.resize(3, 7);
        w.extend_from_slice(&[1]);
        assert_eq!(&*w, &[7, 7, 7, 1]);
        w.resize(6, 9);
        assert_eq!(&*w, &[7, 7, 7, 1, 9, 9]);
        w.truncate(1);
        assert_eq!(w.into_iter().collect::<Vec<u8>>(), vec![7]);
    }
}
