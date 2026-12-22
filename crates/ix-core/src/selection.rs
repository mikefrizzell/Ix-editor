/// Helix-style selection represented as character offsets in a `Rope`.
///
/// `anchor` is the stationary end when extending; `head` is the moving cursor end.
/// Range is half-open `[min, max)` when non-empty; `anchor == head` is an empty cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn point(pos: usize) -> Self {
        Self {
            anchor: pos,
            head: pos,
        }
    }

    pub fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head }
    }

    pub fn min(self) -> usize {
        self.anchor.min(self.head)
    }

    pub fn max(self) -> usize {
        self.anchor.max(self.head)
    }

    pub fn range(self) -> (usize, usize) {
        (self.min(), self.max())
    }

    pub fn is_empty(self) -> bool {
        self.anchor == self.head
    }

    pub fn extend_to(self, head: usize) -> Self {
        Self {
            anchor: self.anchor,
            head,
        }
    }

    pub fn collapse_to(self, pos: usize) -> Self {
        Self::point(pos)
    }

    pub fn clamped(self, len_chars: usize) -> Self {
        Self {
            anchor: self.anchor.min(len_chars),
            head: self.head.min(len_chars),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_bounds_and_extend() {
        let sel = Selection::point(4).extend_to(1);
        assert_eq!(sel.range(), (1, 4));
        assert!(!sel.is_empty());
        assert_eq!(sel.collapse_to(2), Selection::point(2));
    }
}
