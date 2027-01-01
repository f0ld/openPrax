//! Keeps the element with the focus in view. Slint moves the focus with Tab,
//! but does not scroll to it; at large text the next field of a form would
//! then be typed into unseen.

use std::cell::RefCell;

use i_slint_core::accessibility::AccessibleStringProperty;
use i_slint_core::item_tree::{ItemRc, ItemWeak, ParentItemTraversalMode};
#[cfg(test)]
use i_slint_core::items::Clip;
use i_slint_core::items::{AccessibleRole, Flickable};
use i_slint_core::lengths::{LogicalLength, LogicalRect};
use i_slint_core::window::WindowInner;
use slint::ComponentHandle;

use crate::AppWindow;

/// Room above and below: the frame of a field, and a bit of what comes next.
const MARGIN: f32 = 14.0;

thread_local! {
    /// Where everything was before Tab, from the inside to the outside.
    static BEFORE: RefCell<Vec<(ItemWeak, f32)>> = const { RefCell::new(Vec::new()) };
}

pub fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.on_before_tab(move |back| {
        if let Some(ui) = weak.upgrade() {
            make_room(&ui, back);
        }
    });
}

/// After a key was delivered: that is when the focus moves unseen.
pub fn after_key(ui: &AppWindow) {
    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::ZERO, move || {
        if let Some(ui) = weak.upgrade() {
            to_focus(&ui);
        }
    });
}

/// The element with the focus, and every area around it that scrolls, from the
/// inside to the outside.
fn around_focus(ui: &AppWindow) -> Option<(ItemRc, Vec<ItemRc>)> {
    let window = WindowInner::from_pub(ui.window());
    let item = window.focus_item.borrow().upgrade()?;
    let up = |i: &ItemRc| i.parent_item(ParentItemTraversalMode::StopAtPopups);
    let around = std::iter::successors(up(&item), up)
        .filter(|i| i.downcast::<Flickable>().is_some())
        .collect();
    Some((item, around))
}

/// Tab skips a text field that is scrolled away as a whole (Slint 1.18): it is
/// hidden by its own frame, not only by what scrolls. So everything after the
/// focus (or before it, going backwards) gets as much room as there is while
/// the next element is looked for. `to_focus` puts it back before it is drawn.
fn make_room(ui: &AppWindow, back: bool) {
    let Some((item, around)) = around_focus(ui) else {
        return;
    };
    let mut wanted = in_window(&item);
    let mut before = Vec::new();
    for area in around {
        let view = in_window(&area);
        let by = if back {
            view.max_y() - wanted.max_y()
        } else {
            view.min_y() - wanted.min_y()
        };
        if let Some(old) = scroll_by(&area, by) {
            before.push((area.downgrade(), old));
        }
        wanted = view;
    }
    BEFORE.set(before);
}

/// Scrolls everything around the element with the focus until it is in view.
pub fn to_focus(ui: &AppWindow) {
    for (area, old) in BEFORE.take() {
        if let Some(area) = area.upgrade()
            && let Some(flickable) = area.downcast::<Flickable>()
        {
            let now = flickable.as_pin_ref().content_y().get();
            scroll_by(&area, old - now);
        }
    }
    let Some((item, around)) = around_focus(ui) else {
        return;
    };
    // A list has the focus as a whole; what counts is the row the arrows chose.
    let mut wanted = in_window(&chosen_row(&item).unwrap_or(item));
    for area in around {
        let view = in_window(&area);
        scroll_by(&area, distance(wanted, view));
        // Further out, all of this one is to be seen.
        wanted = view;
    }
}

/// The selected row of a list that takes the arrow keys itself.
fn chosen_row(list: &ItemRc) -> Option<ItemRc> {
    fn find(parent: &ItemRc) -> Option<ItemRc> {
        std::iter::successors(parent.first_child(), ItemRc::next_sibling).find_map(|i| {
            let selected = i.accessible_string_property(AccessibleStringProperty::ItemSelected);
            if selected.is_some() {
                // Nothing inside a row is a row.
                return selected.filter(|s| s == "true").map(|_| i);
            }
            find(&i)
        })
    }
    (list.accessible_role() == AccessibleRole::List)
        .then(|| find(list))
        .flatten()
}

/// Moves the content down (up, if negative), and returns where it was.
fn scroll_by(area: &ItemRc, by: f32) -> Option<f32> {
    let flickable = area.downcast::<Flickable>()?;
    let flickable = flickable.as_pin_ref();
    let old = flickable.content_y().get();
    let height = area.geometry().height();
    let least = (height - flickable.content_height().get()).min(0.0);
    let new = (old + by).clamp(least, 0.0);
    if by != 0.0 {
        Flickable::FIELD_OFFSETS
            .content_y()
            .apply_pin(flickable)
            .set(LogicalLength::new(new));
    }
    Some(old)
}

fn in_window(item: &ItemRc) -> LogicalRect {
    let area = item.geometry();
    LogicalRect::new(item.map_to_window(area.origin), area.size)
}

/// What ends below the area that scrolls it, where nobody gets to: a wrapping
/// row that was measured as one line makes such an area too short.
#[cfg(test)]
pub fn cut_off(ui: &AppWindow) -> Vec<String> {
    /// `end` is the lowest place in the window that scrolling can show.
    fn look(item: &ItemRc, end: f32, found: &mut Vec<String>) {
        // What `visible: false` is made of.
        if let Some(clip) = item.downcast::<Clip>()
            && clip.as_pin_ref().is_visibility_clip()
            && clip.as_pin_ref().clip()
        {
            return;
        }
        let mut end = end;
        if let Some(area) = item.downcast::<Flickable>() {
            let area = area.as_pin_ref();
            end = in_window(item).min_y() + area.content_y().get() + area.content_height().get();
        } else if let Some(label) = item.accessible_string_property(AccessibleStringProperty::Label)
        {
            let below = in_window(item).max_y() - end;
            if !label.is_empty() && below > 1.0 {
                found.push(format!("„{}“ by {below}", label.replace('\n', " ")));
            }
        }
        for child in std::iter::successors(item.first_child(), ItemRc::next_sibling) {
            look(&child, end, found);
        }
    }
    let mut found = Vec::new();
    let root = ItemRc::new_root(WindowInner::from_pub(ui.window()).component());
    look(&root, f32::INFINITY, &mut found);
    found
}

/// How far the content has to go down (or up, if negative).
fn distance(wanted: LogicalRect, view: LogicalRect) -> f32 {
    let (top, bottom) = (wanted.min_y() - MARGIN, wanted.max_y() + MARGIN);
    if bottom - top > view.height() {
        // Too large to be seen at once. A long text scrolls to its cursor.
        return if wanted.min_y() > view.max_y() || wanted.max_y() < view.min_y() {
            view.min_y() - top
        } else {
            0.0
        };
    }
    if top < view.min_y() {
        view.min_y() - top
    } else if bottom > view.max_y() {
        view.max_y() - bottom
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use i_slint_core::lengths::{LogicalPoint, LogicalSize};

    use super::*;

    fn rect(y: f32, height: f32) -> LogicalRect {
        LogicalRect::new(LogicalPoint::new(0.0, y), LogicalSize::new(10.0, height))
    }

    #[test]
    fn only_what_is_out_of_view_moves() {
        let view = rect(100.0, 400.0);
        assert_eq!(distance(rect(200.0, 30.0), view), 0.0);
        assert_eq!(distance(rect(490.0, 30.0), view), -(20.0 + MARGIN));
        assert_eq!(distance(rect(60.0, 30.0), view), 40.0 + MARGIN);
        // Larger than the view: only if nothing of it is to be seen.
        assert_eq!(distance(rect(0.0, 900.0), view), 0.0);
        assert_eq!(distance(rect(600.0, 900.0), view), -500.0 + MARGIN);
    }
}
