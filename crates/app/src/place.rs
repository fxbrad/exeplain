#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(self) -> i32 {
        self.right - self.left
    }

    pub fn height(self) -> i32 {
        self.bottom - self.top
    }

    pub fn contains(self, x: i32, y: i32) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }
}

pub fn beside(item: Rect, pointer_x: i32, size: (i32, i32), screen: Rect, scale: f32) -> Rect {
    let (width, height) = size;
    let px = |value: f32| (value * scale).round() as i32;
    let is_row = item.width() > px(300.0);
    let mut left = if is_row {
        pointer_x + px(22.0)
    } else {
        item.right
    };
    let mut top = if is_row {
        item.bottom - height
    } else {
        item.top
    };
    if left + width > screen.right {
        left = screen.right - width;
        top = item.top - height;
        if top < screen.top {
            top = item.bottom;
        }
    }
    clamp(left, top, size, screen)
}

pub fn clamp(left: i32, top: i32, size: (i32, i32), screen: Rect) -> Rect {
    let (width, height) = size;
    let left = left.min(screen.right - width).max(screen.left);
    let top = top.min(screen.bottom - height).max(screen.top);
    Rect {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

pub fn on_the_way(item: Rect, popup: Rect, start_x: i32, x: i32, y: i32) -> bool {
    let bridge = Rect {
        left: start_x.min(popup.left),
        top: item.top.min(popup.top),
        right: start_x.max(popup.left),
        bottom: item.bottom,
    };
    popup.contains(x, y) || (item.contains(x, y) && bridge.contains(x, y))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };

    fn row(top: i32) -> Rect {
        Rect {
            left: 200,
            top,
            right: 800,
            bottom: top + 28,
        }
    }

    #[test]
    fn sits_next_to_the_pointer_on_a_row() {
        let popup = beside(row(500), 300, (240, 36), SCREEN, 1.0);
        assert_eq!((popup.left, popup.bottom), (322, 528));
    }

    #[test]
    fn moves_off_the_pointer_at_the_screen_edge() {
        let item = Rect {
            left: 1300,
            right: 1900,
            ..row(500)
        };
        let popup = beside(item, 1850, (240, 36), SCREEN, 1.0);
        assert_eq!((popup.right, popup.bottom), (1920, 500));
        assert!(!popup.contains(1850, 510));
    }

    #[test]
    fn sits_right_of_a_large_icon() {
        let icon = Rect {
            left: 200,
            top: 100,
            right: 310,
            bottom: 230,
        };
        let popup = beside(icon, 250, (240, 36), SCREEN, 1.0);
        assert_eq!((popup.left, popup.top), (310, 100));
    }

    #[test]
    fn stays_open_while_the_pointer_travels_to_it() {
        let popup = beside(row(500), 300, (240, 36), SCREEN, 1.0);
        assert!(on_the_way(row(500), popup, 300, 311, 512));
        assert!(!on_the_way(row(500), popup, 300, 250, 512));
        assert!(!on_the_way(row(500), popup, 300, 311, 540));
    }

    #[test]
    fn grows_without_leaving_the_screen() {
        let popup = clamp(322, 1000, (320, 200), SCREEN);
        assert_eq!(popup.bottom, 1040);
    }
}
