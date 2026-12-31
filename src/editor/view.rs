//! The widget that shows a document: scrolling, mouse and keyboard input, painting.

use std::cell::RefCell;
use std::ops::Range;
use std::sync::Arc;

use egui::text::LayoutJob;
use egui::{
    Align2, Color32, Context, CursorIcon, Event, EventFilter, FontFamily, FontId, Id, ImeEvent, Key, Modifiers,
    Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;

use super::buffer::{Selection, Selections, line_end, line_start, word_at};
use super::edit::{Cell, Cursors, EditCommand, Motion};
use super::layout::{Block, EDITOR_FONTS, Layout, TableCache, ViewStyle, is_invisible};
use crate::formatting::markdown::Markdown;
use crate::settings::CursorStyle;

/// The block at the top of the view, and how much of it is scrolled away.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scroll {
    pub line: usize,
    pub part: usize,
    pub offset: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reveal {
    /// Scroll as little as possible.
    Nearest,
    Center,
}

#[derive(Clone, Debug)]
enum Drag {
    Chars(usize),
    Words(Range<usize>),
    Lines(Range<usize>),
    Column(Cell),
    /// The selected text itself. `target` is set once the pointer has moved.
    Text {
        origin: Pos2,
        target: Option<usize>,
    },
    Scrollbar {
        grab: f32,
    },
    HorizontalScrollbar {
        grab: f32,
    },
}

#[derive(Default)]
pub struct ViewState {
    pub cursors: Cursors,
    pub scroll: Scroll,
    pub scroll_x: f32,
    pub reveal: Option<Reveal>,
    /// The widest line that was visible so far.
    content_width: f32,
    drag: Option<Drag>,
    clicks: (f64, Pos2, u32),
    preedit: String,
    last_input: f64,
    tables: RefCell<TableCache>,
}

/// What the user wants to do with the document.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Edit(EditCommand),
    Copy,
    Cut,
    Drop { to: usize, copy: bool },
    OpenLink(String),
    ToggleTask(usize),
    ContextMenu,
}

/// The parts of a document that the view shows.
pub struct Content<'a> {
    pub rope: &'a Rope,
    pub revision: u64,
    pub markdown: Option<&'a Markdown>,
    pub matches: &'a [Range<usize>],
    pub current_match: Option<Range<usize>>,
}

/// Asks whether a word is misspelled.
pub type Misspelled<'a> = Option<&'a mut dyn FnMut(&str) -> bool>;

const SCROLLBAR: f32 = 12.0;

struct Geometry {
    gutter: f32,
    text: Rect,
    bar: Rect,
}

fn geometry(rect: Rect, style: &ViewStyle, lines: usize) -> Geometry {
    let digits = (lines.max(1).ilog10() + 1).max(3) as f32;
    let gutter = if style.line_numbers { (digits + 2.0) * style.space } else { 0.0 };
    let bar = Rect::from_min_max(pos2(rect.right() - SCROLLBAR, rect.top()), rect.max);
    let left = rect.left() + gutter + style.padding;
    let right = (bar.left() - style.padding.min(4.0)).max(left + style.space);
    let top = rect.top() + style.padding.min(rect.height() / 4.0) * 0.5;
    Geometry { gutter, text: Rect::from_min_max(pos2(left, top), pos2(right, rect.bottom())), bar }
}

impl ViewState {
    pub fn with_cursors(cursors: Cursors) -> Self {
        Self { cursors, ..Default::default() }
    }

    pub fn show_cursor(&mut self, reveal: Reveal) {
        self.reveal = Some(reveal);
    }

    pub fn has_preedit(&self) -> bool {
        !self.preedit.is_empty()
    }

    pub fn layout<'a>(
        &'a self,
        ctx: &'a Context,
        rect: Rect,
        style: &'a ViewStyle,
        content: &Content<'a>,
        focused: bool,
    ) -> Layout<'a> {
        let geometry = geometry(rect, style, content.rope.len_lines());
        let open_lines = if focused {
            let list = self.cursors.selections.list();
            let line = |pos: usize| content.rope.char_to_line(pos.min(content.rope.len_chars()));
            line(list[0].start())..line(list[list.len() - 1].end()) + 1
        } else {
            0..0
        };
        Layout {
            ctx,
            rope: content.rope,
            revision: content.revision,
            style,
            markdown: content.markdown,
            wrap_width: geometry.text.width(),
            height: geometry.text.height(),
            open_lines,
            tables: &self.tables,
        }
    }

    // -----------------------------------------------------------------------------------------
    // Scrolling

    fn scrolled(layout: &Layout, mut scroll: Scroll, dy: f32) -> Scroll {
        scroll.line = scroll.line.min(layout.lines() - 1);
        scroll.part = scroll.part.min(layout.parts(scroll.line) - 1);
        scroll.offset += dy;
        while scroll.offset < 0.0 {
            let Some((line, part)) = layout.previous(scroll.line, scroll.part) else {
                scroll.offset = 0.0;
                break;
            };
            (scroll.line, scroll.part) = (line, part);
            scroll.offset += layout.block(line, part).height;
        }
        loop {
            let height = layout.block(scroll.line, scroll.part).height;
            if scroll.offset < height {
                break;
            }
            let Some((line, part)) = layout.next(scroll.line, scroll.part) else {
                scroll.offset = height;
                break;
            };
            (scroll.line, scroll.part) = (line, part);
            scroll.offset -= height;
        }
        scroll
    }

    /// The last position that still fills the view.
    fn max_scroll(layout: &Layout) -> Scroll {
        let line = layout.lines() - 1;
        let part = layout.parts(line) - 1;
        let height = layout.block(line, part).height;
        let visible = if layout.style.scroll_past_end { height } else { layout.height - layout.style.row_height * 0.5 };
        let end = Scroll { line, part, offset: height };
        Self::scrolled(layout, end, -visible.max(height.min(layout.height)))
    }

    /// Scroll positions as a single number: lines, with fractions for parts and offsets.
    fn position(layout: &Layout, scroll: Scroll) -> f32 {
        let height = layout.block(scroll.line, scroll.part).height;
        let within = (scroll.part as f32 + (scroll.offset / height).min(1.0)) / layout.parts(scroll.line) as f32;
        scroll.line as f32 + within
    }

    fn at_position(layout: &Layout, position: f32) -> Scroll {
        let line = (position.max(0.0) as usize).min(layout.lines() - 1);
        let parts = layout.parts(line);
        let within = (position - line as f32).clamp(0.0, 1.0) * parts as f32;
        let part = (within as usize).min(parts - 1);
        Scroll { line, part, offset: (within - part as f32) * layout.block(line, part).height }
    }

    pub fn scroll_by(&mut self, layout_of: &Layout, dy: f32) -> Scroll {
        let max = Self::max_scroll(layout_of);
        let new = Self::scrolled(layout_of, self.scroll, dy);
        self.scroll = if (new.line, new.part, new.offset) > (max.line, max.part, max.offset) { max } else { new };
        self.scroll
    }

    /// The scroll position that shows the cursor.
    fn revealed(&self, layout: &Layout, how: Reveal) -> Scroll {
        let head = self.cursors.selections.primary().head;
        let (line, part) = layout.part_of(head);
        let block = layout.block(line, part);
        let (row, _) = block.locate(head - block.start);
        let (top, bottom) = block.row_span(row);
        let centered = || {
            let at = Scroll { line, part, offset: top };
            Self::scrolled(layout, at, -(layout.height - (bottom - top)) / 2.0)
        };
        if how == Reveal::Center {
            return centered();
        }
        let current = self.scroll;
        if (line, part, top) < (current.line, current.part, current.offset) {
            // Far away, some text around the cursor helps.
            return if line + 60 < current.line { centered() } else { Scroll { line, part, offset: top } };
        }
        let mut y = -current.offset;
        let mut at = (current.line, current.part);
        while at != (line, part) {
            y += layout.block(at.0, at.1).height;
            match layout.next(at.0, at.1) {
                Some(next) if y < layout.height => at = next,
                _ => break,
            }
        }
        if at == (line, part) && y + bottom <= layout.height {
            return current;
        }
        if line > current.line + 200 {
            return centered();
        }
        Self::scrolled(layout, Scroll { line, part, offset: bottom }, -layout.height)
    }

    // -----------------------------------------------------------------------------------------
    // Input

    fn visible_blocks(&self, layout: &Layout) -> Vec<(f32, Block)> {
        let mut y = -self.scroll.offset;
        let mut blocks = Vec::new();
        let mut at = Some((self.scroll.line.min(layout.lines() - 1), self.scroll.part));
        while let Some((line, part)) = at {
            let block = layout.block(line, part);
            let height = block.height;
            blocks.push((y, block));
            y += height;
            at = if y < layout.height { layout.next(line, part) } else { None };
        }
        blocks
    }

    /// The position in the text, and how far the pointer is to the right of the end of the row.
    fn hit(&self, layout: &Layout, text: Rect, pointer: Pos2) -> (usize, f32) {
        let (x, y) = (pointer.x - text.left() + self.scroll_x, pointer.y - text.top());
        let blocks = self.visible_blocks(layout);
        let Some((top, block)) = blocks.iter().rev().find(|(top, _)| *top <= y).or(blocks.first()) else {
            return (0, 0.0);
        };
        let row = (0..block.rows()).find(|r| y - top < block.row_span(*r).1).unwrap_or(block.rows().saturating_sub(1));
        let column = block.column(row, x);
        let end = block.galley.rows.get(row).map_or(0, |r| r.glyphs.len());
        let beyond = if column == end { (x - block.x(row, end)).max(0.0) } else { 0.0 };
        (block.start + block.row_start(row) + column, beyond)
    }

    fn cell(&self, layout: &Layout, text: Rect, pointer: Pos2) -> Cell {
        let (pos, beyond) = self.hit(layout, text, pointer);
        let line = layout.rope.char_to_line(pos);
        (line, pos - line_start(layout.rope, line) + (beyond / layout.style.space).round() as usize)
    }

    /// Handles mouse and keyboard. Selections change right away, everything else is returned.
    pub fn input(
        &mut self,
        ui: &mut Ui,
        id: Id,
        rect: Rect,
        style: &ViewStyle,
        content: &Content,
    ) -> (Response, Vec<Action>) {
        let response = ui.interact(rect, id, Sense::click_and_drag());
        let ctx = ui.ctx().clone();
        let mut actions = Vec::new();
        let focused = response.has_focus();
        if focused {
            let filter = EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
            ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
            self.keyboard(&ctx, &mut actions);
        }
        self.mouse(&ctx, &response, rect, style, content, focused, &mut actions);
        if response.hovered() {
            let delta = ctx.input(|i| i.smooth_scroll_delta()) * style.scroll_speed;
            if delta != Vec2::ZERO {
                let scroll = {
                    let layout = self.layout(&ctx, rect, style, content, focused);
                    let max = Self::max_scroll(&layout);
                    let new = Self::scrolled(&layout, self.scroll, -delta.y);
                    let beyond = (new.line, new.part, new.offset) > (max.line, max.part, max.offset);
                    if beyond && delta.y < 0.0 { max } else { new }
                };
                if delta.y != 0.0 {
                    self.scroll = scroll;
                }
                self.scroll_x = (self.scroll_x - delta.x).max(0.0);
                self.reveal = None;
            }
        }
        if !actions.is_empty() || response.is_pointer_button_down_on() {
            self.last_input = ctx.input(|i| i.time);
        }
        (response, actions)
    }

    fn keyboard(&mut self, ctx: &Context, actions: &mut Vec<Action>) {
        for event in ctx.input(|i| i.events.clone()) {
            let command = match event {
                Event::Text(text) => EditCommand::Insert(text),
                Event::Paste(text) => EditCommand::Paste(text),
                Event::Copy => {
                    actions.push(Action::Copy);
                    continue;
                }
                Event::Cut => {
                    actions.push(Action::Cut);
                    continue;
                }
                Event::Ime(ImeEvent::Preedit { text, .. }) => {
                    self.preedit = text;
                    continue;
                }
                Event::Ime(ImeEvent::Commit(text)) => {
                    self.preedit.clear();
                    if text.is_empty() {
                        continue;
                    }
                    EditCommand::Insert(text)
                }
                Event::Key { key, pressed: true, modifiers, .. } => match key_command(key, modifiers) {
                    Some(command) if self.preedit.is_empty() => command,
                    _ => continue,
                },
                _ => continue,
            };
            actions.push(Action::Edit(command));
        }
    }

    fn mouse(
        &mut self,
        ctx: &Context,
        response: &Response,
        rect: Rect,
        style: &ViewStyle,
        content: &Content,
        focused: bool,
        actions: &mut Vec<Action>,
    ) {
        let rope = content.rope;
        let geometry = geometry(rect, style, rope.len_lines());
        let (pointer, pressed, secondary, down, modifiers, now) = ctx.input(|i| {
            let p = &i.pointer;
            (p.interact_pos(), p.primary_pressed(), p.secondary_pressed(), p.primary_down(), i.modifiers, i.time)
        });
        for event in ctx.input(|i| i.events.clone()) {
            if let Event::MiddleClickPaste { pos, text } = event
                && response.hovered()
            {
                let (at, _) = self.hit(&self.layout(ctx, rect, style, content, focused), geometry.text, pos);
                self.cursors.set(Selection::caret(at));
                response.request_focus();
                actions.push(Action::Edit(EditCommand::Paste(text)));
            }
        }
        let Some(pointer) = pointer else { return };
        let on_bar = geometry.bar.contains(pointer);
        if response.hovered() && self.drag.is_none() {
            let link = modifiers.command.then(|| self.link_at(ctx, rect, style, content, focused, pointer)).flatten();
            ctx.set_cursor_icon(if on_bar || pointer.x < rect.left() + geometry.gutter {
                CursorIcon::Default
            } else if link.is_some() {
                CursorIcon::PointingHand
            } else {
                CursorIcon::Text
            });
        }
        if response.contains_pointer() && secondary && !on_bar {
            response.request_focus();
            let (at, _) = self.hit(&self.layout(ctx, rect, style, content, focused), geometry.text, pointer);
            let inside = self.cursors.selections.list().iter().any(|s| !s.is_empty() && s.range().contains(&at));
            if !inside {
                self.cursors.set(Selection::caret(at));
            }
            actions.push(Action::ContextMenu);
        }
        if pressed && response.is_pointer_button_down_on() {
            response.request_focus();
            self.preedit.clear();
            self.press(ctx, rect, &geometry, style, content, focused, pointer, modifiers, now, actions);
        }
        if !down {
            if let Some(Drag::Text { target, .. }) = self.drag.take() {
                match target {
                    Some(to) => actions.push(Action::Drop { to, copy: modifiers.command }),
                    // A click without movement puts the cursor there.
                    None => {
                        let layout = self.layout(ctx, rect, style, content, focused);
                        let at = self.hit(&layout, geometry.text, pointer).0;
                        self.cursors.set(Selection::caret(at));
                    }
                }
            }
            return;
        }
        if !pressed && self.drag.is_some() {
            self.dragging(ctx, rect, &geometry, style, content, focused, pointer);
        }
    }

    fn link_at(
        &self,
        ctx: &Context,
        rect: Rect,
        style: &ViewStyle,
        content: &Content,
        focused: bool,
        pointer: Pos2,
    ) -> Option<String> {
        let layout = self.layout(ctx, rect, style, content, focused);
        let (at, beyond) = self.hit(&layout, geometry(rect, style, content.rope.len_lines()).text, pointer);
        if beyond > 0.0 {
            return None;
        }
        content.markdown?.link_at(content.rope.char_to_byte(at)).map(str::to_owned)
    }

    fn press(
        &mut self,
        ctx: &Context,
        rect: Rect,
        geometry: &Geometry,
        style: &ViewStyle,
        content: &Content,
        focused: bool,
        pointer: Pos2,
        modifiers: Modifiers,
        now: f64,
        actions: &mut Vec<Action>,
    ) {
        let rope = content.rope;
        if geometry.bar.contains(pointer) {
            let handle = self.handle(ctx, rect, geometry, style, content, focused);
            let grab = if handle.contains(pointer) { pointer.y - handle.top() } else { handle.height() / 2.0 };
            self.drag = Some(Drag::Scrollbar { grab });
            self.dragging(ctx, rect, geometry, style, content, focused, pointer);
            return;
        }
        if let Some(handle) = self.horizontal_handle(geometry, style)
            && pointer.y > rect.bottom() - SCROLLBAR
        {
            let grab = if handle.contains(pointer) { pointer.x - handle.left() } else { handle.width() / 2.0 };
            self.drag = Some(Drag::HorizontalScrollbar { grab });
            self.dragging(ctx, rect, geometry, style, content, focused, pointer);
            return;
        }
        if modifiers.command
            && let Some(link) = self.link_at(ctx, rect, style, content, focused, pointer)
        {
            actions.push(Action::OpenLink(link));
            return;
        }
        let (at, cell, task) = {
            let layout = self.layout(ctx, rect, style, content, focused);
            let (at, _) = self.hit(&layout, geometry.text, pointer);
            let task = self.task_at(&layout, geometry.text, pointer);
            (at, self.cell(&layout, geometry.text, pointer), task)
        };
        if let Some(task) = task {
            actions.push(Action::ToggleTask(task));
            return;
        }
        let count = {
            let (time, pos, count) = self.clicks;
            if now - time < 0.4 && pos.distance(pointer) < 5.0 { count % 3 + 1 } else { 1 }
        };
        self.clicks = (now, pointer, count);
        let line = rope.char_to_line(at);
        let whole_line = || {
            let end = if line + 1 < rope.len_lines() { line_start(rope, line + 1) } else { rope.len_chars() };
            line_start(rope, line)..end
        };
        self.cursors.column = None;
        if pointer.x < rect.left() + geometry.gutter || count == 3 {
            let range = whole_line();
            self.cursors.set(Selection::new(range.start, range.end));
            self.drag = Some(Drag::Lines(range));
        } else if modifiers.alt {
            let anchor = if modifiers.shift { self.column_anchor(rope) } else { cell };
            self.cursors.set_column(rope, anchor, cell);
            self.drag = Some(Drag::Column(anchor));
        } else if modifiers.command {
            self.cursors.selections.add(Selection::caret(at));
            self.drag = None;
        } else if modifiers.shift {
            let anchor = self.cursors.selections.primary().anchor;
            self.cursors.set(Selection::new(anchor, at));
            self.drag = Some(Drag::Chars(anchor));
        } else if count == 2 {
            let range = word_at(rope, at);
            self.cursors.set(Selection::new(range.start, range.end));
            self.drag = Some(Drag::Words(range));
        } else if style.drag_text
            && !self.cursors.selections.is_multiple()
            && self.cursors.selections.primary().range().contains(&at)
        {
            self.drag = Some(Drag::Text { origin: pointer, target: None });
        } else {
            self.cursors.set(Selection::caret(at));
            self.drag = Some(Drag::Chars(at));
        }
    }

    fn column_anchor(&self, rope: &Rope) -> Cell {
        let anchor = self.cursors.selections.primary().anchor;
        let line = rope.char_to_line(anchor);
        (line, anchor - line_start(rope, line))
    }

    fn task_at(&self, layout: &Layout, text: Rect, pointer: Pos2) -> Option<usize> {
        for (top, block) in self.visible_blocks(layout) {
            for (offset, _) in &block.decor.tasks {
                if self.task_rect(&block, *offset, text, top).contains(pointer) {
                    return Some(block.start + offset);
                }
            }
        }
        None
    }

    fn task_rect(&self, block: &Block, offset: usize, text: Rect, top: f32) -> Rect {
        let (row, column) = block.locate(offset);
        let (y0, y1) = block.row_span(row);
        let x = text.left() - self.scroll_x + block.x(row, column);
        let size = ((y1 - y0) * 0.7).round();
        Rect::from_min_size(pos2(x, text.top() + top + ((y1 - y0 - size) / 2.0) + y0), Vec2::splat(size))
    }

    fn dragging(
        &mut self,
        ctx: &Context,
        rect: Rect,
        geometry: &Geometry,
        style: &ViewStyle,
        content: &Content,
        focused: bool,
        pointer: Pos2,
    ) {
        let Some(mut drag) = self.drag.clone() else { return };
        let rope = content.rope;
        match drag {
            Drag::Scrollbar { grab } => {
                let handle = self.handle(ctx, rect, geometry, style, content, focused);
                let layout = self.layout(ctx, rect, style, content, focused);
                let max = Self::position(&layout, Self::max_scroll(&layout));
                let track = (geometry.bar.height() - handle.height()).max(1.0);
                let fraction = ((pointer.y - grab - geometry.bar.top()) / track).clamp(0.0, 1.0);
                self.scroll = Self::at_position(&layout, fraction * max);
                return;
            }
            Drag::HorizontalScrollbar { grab } => {
                if let Some(handle) = self.horizontal_handle(geometry, style) {
                    let track = (geometry.text.width() - handle.width()).max(1.0);
                    let fraction = ((pointer.x - grab - geometry.text.left()) / track).clamp(0.0, 1.0);
                    self.scroll_x = fraction * (self.content_width - geometry.text.width()).max(0.0);
                }
                return;
            }
            _ => {}
        }
        // Beyond the edge the text scrolls along.
        let beyond = (pointer.y - rect.bottom()).max(0.0) + (pointer.y - rect.top()).min(0.0);
        if beyond != 0.0 {
            let scroll = {
                let layout = self.layout(ctx, rect, style, content, focused);
                let max = Self::max_scroll(&layout);
                let new = Self::scrolled(&layout, self.scroll, beyond.clamp(-60.0, 60.0) * 0.5);
                if (new.line, new.part, new.offset) > (max.line, max.part, max.offset) { max } else { new }
            };
            self.scroll = scroll;
            ctx.request_repaint();
        }
        if !style.wrap {
            let beyond = (pointer.x - geometry.text.right()).max(0.0) + (pointer.x - geometry.text.left()).min(0.0);
            if beyond != 0.0 {
                self.scroll_x = (self.scroll_x + beyond.clamp(-40.0, 40.0) * 0.5).max(0.0);
                ctx.request_repaint();
            }
        }
        let (at, cell) = {
            let layout = self.layout(ctx, rect, style, content, focused);
            (self.hit(&layout, geometry.text, pointer).0, self.cell(&layout, geometry.text, pointer))
        };
        let extend = |range: &Range<usize>, new: Range<usize>| {
            if new.start < range.start {
                Selection::new(range.end, new.start)
            } else {
                Selection::new(range.start, new.end.max(range.end))
            }
        };
        match &mut drag {
            Drag::Chars(anchor) => self.cursors.set(Selection::new(*anchor, at)),
            Drag::Words(range) => self.cursors.set(extend(range, word_at(rope, at))),
            Drag::Lines(range) => {
                let line = rope.char_to_line(at);
                let end = if line + 1 < rope.len_lines() { line_start(rope, line + 1) } else { rope.len_chars() };
                self.cursors.set(extend(range, line_start(rope, line)..end));
            }
            Drag::Column(anchor) => self.cursors.set_column(rope, *anchor, cell),
            Drag::Text { origin, target } => {
                if target.is_some() || origin.distance(pointer) > 4.0 {
                    *target = Some(at);
                    ctx.set_cursor_icon(CursorIcon::Grabbing);
                }
            }
            Drag::Scrollbar { .. } | Drag::HorizontalScrollbar { .. } => {}
        }
        self.drag = Some(drag);
    }

    // -----------------------------------------------------------------------------------------
    // Scrollbars

    fn handle(
        &self,
        ctx: &Context,
        rect: Rect,
        geometry: &Geometry,
        style: &ViewStyle,
        content: &Content,
        focused: bool,
    ) -> Rect {
        let layout = self.layout(ctx, rect, style, content, focused);
        self.handle_rect(&layout, geometry.bar)
    }

    fn handle_rect(&self, layout: &Layout, bar: Rect) -> Rect {
        let max = Self::position(layout, Self::max_scroll(layout));
        if max <= 0.0 {
            return Rect::NOTHING;
        }
        let total = layout.lines() as f32;
        let visible = (total - max).max(0.0);
        let height = (bar.height() * visible / total).clamp(28.0_f32.min(bar.height()), bar.height());
        let fraction = (Self::position(layout, self.scroll) / max).clamp(0.0, 1.0);
        Rect::from_min_size(pos2(bar.left(), bar.top() + fraction * (bar.height() - height)), vec2(bar.width(), height))
    }

    fn horizontal_handle(&self, geometry: &Geometry, style: &ViewStyle) -> Option<Rect> {
        let view = geometry.text.width();
        if style.wrap || self.content_width <= view {
            return None;
        }
        let width = (view * view / self.content_width).max(28.0);
        let fraction = (self.scroll_x / (self.content_width - view)).clamp(0.0, 1.0);
        let left = geometry.text.left() + fraction * (view - width);
        Some(Rect::from_min_size(pos2(left, geometry.bar.bottom() - SCROLLBAR), vec2(width, SCROLLBAR)))
    }

    // -----------------------------------------------------------------------------------------
    // Painting

    pub fn paint(
        &mut self,
        ui: &Ui,
        response: &Response,
        rect: Rect,
        style: &ViewStyle,
        content: &Content,
        misspelled: Misspelled,
    ) {
        let ctx = ui.ctx();
        let focused = response.has_focus();
        let geometry = geometry(rect, style, content.rope.len_lines());
        self.cursors.selections.clamp(content.rope.len_chars());
        let reveal = self.reveal.take();
        let scroll = {
            let layout = self.layout(ctx, rect, style, content, focused);
            let max = Self::max_scroll(&layout);
            let wanted = match reveal {
                Some(how) => self.revealed(&layout, how),
                None => Self::scrolled(&layout, self.scroll, 0.0),
            };
            if (wanted.line, wanted.part, wanted.offset) > (max.line, max.part, max.offset) { max } else { wanted }
        };
        self.scroll = scroll;
        if reveal.is_some() {
            self.last_input = ctx.input(|i| i.time);
        }
        self.reveal_horizontally(ctx, rect, &geometry, style, content, focused, reveal.is_some());

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, style.colors.editor);
        let layout = self.layout(ctx, rect, style, content, focused);
        let blocks = self.visible_blocks(&layout);
        let widest = blocks.iter().map(|(_, b)| b.galley.size().x).fold(0.0, f32::max) + style.space * 2.0;
        let text_painter = painter.with_clip_rect(Rect::from_min_max(
            pos2(geometry.text.left() - style.padding.min(3.0), rect.top()),
            pos2(geometry.bar.left(), rect.bottom()),
        ));
        self.paint_blocks(&painter, &text_painter, &geometry, rect, style, content, &blocks, focused, misspelled);
        self.paint_cursor(ui, response, &text_painter, &geometry, rect, style, &blocks, focused);
        self.paint_bars(ctx, &painter, &geometry, style, &layout, response.hovered());
        accessible_text(ctx, response, &geometry, &blocks, &self.cursors.selections, self.scroll_x);
        self.content_width = if style.wrap { 0.0 } else { self.content_width.max(widest) };
    }

    fn reveal_horizontally(
        &mut self,
        ctx: &Context,
        rect: Rect,
        geometry: &Geometry,
        style: &ViewStyle,
        content: &Content,
        focused: bool,
        reveal: bool,
    ) {
        if style.wrap {
            self.scroll_x = 0.0;
            return;
        }
        let width = geometry.text.width();
        if reveal {
            let x = {
                let layout = self.layout(ctx, rect, style, content, focused);
                let head = self.cursors.selections.primary().head;
                let (line, part) = layout.part_of(head);
                let block = layout.block(line, part);
                let (row, column) = block.locate(head - block.start);
                block.x(row, column)
            };
            let margin = (style.space * 4.0).min(width / 4.0);
            self.content_width = self.content_width.max(x + style.space * 2.0);
            if x < self.scroll_x + if self.scroll_x > 0.0 { margin } else { 0.0 } {
                self.scroll_x = (x - margin).max(0.0);
            } else if x > self.scroll_x + width - margin {
                self.scroll_x = x - width + margin;
            }
        } else {
            self.scroll_x = self.scroll_x.min((self.content_width - width).max(0.0));
        }
    }

    fn paint_blocks(
        &self,
        painter: &Painter,
        text_painter: &Painter,
        geometry: &Geometry,
        rect: Rect,
        style: &ViewStyle,
        content: &Content,
        blocks: &[(f32, Block)],
        focused: bool,
        mut misspelled: Misspelled,
    ) {
        let colors = &style.colors;
        let selections = self.cursors.selections.list();
        let current_line = content.rope.char_to_line(self.cursors.selections.primary().head);
        for (top, block) in blocks {
            let origin = pos2(geometry.text.left() - self.scroll_x, geometry.text.top() + top);
            let full_width = |y0: f32, y1: f32| {
                Rect::from_min_max(pos2(geometry.text.left() - 3.0, y0), pos2(geometry.text.right(), y1))
            };
            if style.current_line && block.line == current_line && focused {
                let band =
                    Rect::from_min_max(pos2(rect.left(), origin.y), pos2(geometry.bar.left(), origin.y + block.height));
                painter.rect_filled(band, 0.0, colors.current_line);
            }
            self.paint_decor(
                text_painter,
                block,
                origin,
                full_width(origin.y, origin.y + block.height),
                geometry,
                style,
            );
            // Ranges of the document as rectangles, one for each row.
            let rects = |range: &Range<usize>, whole_line: bool| -> Vec<Rect> {
                if range.end < block.start || range.start > block.end() {
                    return Vec::new();
                }
                let (from, to) = (range.start.max(block.start) - block.start, range.end.min(block.end()) - block.start);
                let ((row0, column0), (row1, column1)) = (block.locate(from), block.locate(to));
                let mut out = Vec::new();
                for row in row0..=row1 {
                    let left = block.x(row, if row == row0 { column0 } else { 0 });
                    let len = block.galley.rows.get(row).map_or(0, |r| r.glyphs.len());
                    let mut right = block.x(row, if row == row1 { column1 } else { len });
                    // A selected line ending is visible as a small piece behind the text.
                    if whole_line && row + 1 == block.rows() && range.end > block.end() {
                        right += style.space * 0.7;
                    }
                    let (y0, y1) = block.row_span(row);
                    if right > left {
                        out.push(Rect::from_min_max(origin + vec2(left, y0), origin + vec2(right, y1)));
                    }
                }
                out
            };
            let first = content.matches.partition_point(|m| m.end <= block.start);
            for range in content.matches[first..].iter().take_while(|m| m.start < block.end()) {
                let current = content.current_match.as_ref() == Some(range);
                for r in rects(range, false) {
                    text_painter.rect_filled(r, 2.0, if current { colors.search_current } else { colors.search_match });
                }
            }
            let first = selections.partition_point(|s| s.end() < block.start);
            for selection in selections[first..].iter().take_while(|s| s.start() <= block.end()) {
                if !selection.is_empty() && content.current_match.as_ref() != Some(&selection.range()) {
                    for r in rects(&selection.range(), true) {
                        text_painter.rect_filled(r, 0.0, colors.selection);
                    }
                }
            }
            text_painter.galley(origin, block.galley.clone(), colors.editor_text);
            if style.whitespace || style.guides {
                self.paint_whitespace(text_painter, block, origin, style, content.rope);
            }
            for (offset, done) in &block.decor.tasks {
                let r = self.task_rect(block, *offset, geometry.text, *top);
                text_painter.rect(
                    r,
                    3.0,
                    Color32::TRANSPARENT,
                    Stroke::new(1.3, colors.text_muted),
                    StrokeKind::Inside,
                );
                if *done {
                    text_painter.rect_filled(r, 3.0, colors.accent);
                    let point = |x: f32, y: f32| r.min + vec2(x, y) * r.width();
                    let check = vec![point(0.22, 0.52), point(0.43, 0.72), point(0.78, 0.3)];
                    text_painter.add(Shape::line(check, Stroke::new(1.6, colors.accent_text)));
                }
            }
            if let Some(misspelled) = &mut misspelled {
                self.paint_misspelled(text_painter, block, origin, style, content, *misspelled);
            }
            if style.line_numbers && block.part == 0 {
                let color = if block.line == current_line { colors.line_number_active } else { colors.line_number };
                let (y0, y1) = block.row_span(0);
                painter.text(
                    pos2(rect.left() + geometry.gutter - style.space, origin.y + (y0 + y1) / 2.0),
                    Align2::RIGHT_CENTER,
                    block.line + 1,
                    FontId::new(style.size * 0.9, FontFamily::Name(EDITOR_FONTS[0].into())),
                    color,
                );
            }
        }
    }

    fn paint_decor(
        &self,
        painter: &Painter,
        block: &Block,
        origin: Pos2,
        band: Rect,
        geometry: &Geometry,
        style: &ViewStyle,
    ) {
        let colors = &style.colors;
        if block.decor.code {
            painter.rect_filled(band, 0.0, colors.code_background);
        }
        if block.decor.quote {
            let bar = Rect::from_min_size(pos2(origin.x, band.top()), vec2(3.0, band.height()));
            painter.rect_filled(bar, 0.0, colors.border);
        }
        if block.decor.rule {
            let line = band.left() + 3.0..=geometry.text.right();
            painter.hline(line, band.center().y, Stroke::new(1.0, colors.text_muted));
        }
        if let Some(columns) = &block.decor.table {
            let stroke = Stroke::new(1.0, colors.border);
            let right = origin.x + columns.last().copied().unwrap_or(0.0);
            let bottom = if block.decor.table_rule { band.center().y } else { band.bottom() };
            painter.hline(origin.x..=right, bottom, stroke);
            if block.decor.table_top {
                painter.hline(origin.x..=right, band.top(), stroke);
            }
            for x in columns.iter() {
                painter.vline(origin.x + x, band.y_range(), stroke);
            }
        }
    }

    fn paint_whitespace(&self, painter: &Painter, block: &Block, origin: Pos2, style: &ViewStyle, rope: &Rope) {
        let color = style.colors.whitespace;
        if style.guides && block.part == 0 {
            // The indentation in columns decides how many guides there are.
            let mut column = 0;
            for c in rope.chars_at(block.start).take(block.len.min(400)) {
                match c {
                    ' ' => column += 1,
                    '\t' => column += style.tab_width - column % style.tab_width,
                    _ => break,
                }
            }
            for level in 0..column.div_ceil(style.tab_width) {
                let x = origin.x + (level * style.tab_width) as f32 * style.space + 0.5;
                painter.vline(x, origin.y..=origin.y + block.height, Stroke::new(1.0, style.colors.guide));
            }
        }
        if !style.whitespace {
            return;
        }
        let mut chars = rope.chars_at(block.start);
        for (i, row) in block.galley.rows.iter().enumerate() {
            let (y0, y1) = block.row_span(i);
            let y = origin.y + (y0 + y1) / 2.0;
            for column in 0..row.glyphs.len() {
                let c = chars.next().unwrap_or(' ');
                if !matches!(c, ' ' | '\t' | '\u{a0}') {
                    continue;
                }
                let (left, right) = (origin.x + block.x(i, column), origin.x + block.x(i, column + 1));
                if c == '\t' {
                    let (a, b) = (pos2(left + 2.0, y), pos2(right - 2.0, y));
                    let stroke = Stroke::new(1.0, color);
                    painter.line_segment([a, b], stroke);
                    painter.line_segment([b, b + vec2(-3.0, -3.0)], stroke);
                    painter.line_segment([b, b + vec2(-3.0, 3.0)], stroke);
                } else {
                    painter.circle_filled(pos2((left + right) / 2.0, y), (style.size * 0.07).max(0.8), color);
                }
            }
        }
    }

    fn paint_misspelled(
        &self,
        painter: &Painter,
        block: &Block,
        origin: Pos2,
        style: &ViewStyle,
        content: &Content,
        misspelled: &mut dyn FnMut(&str) -> bool,
    ) {
        let text = content.rope.slice(block.start..block.end()).to_string();
        let cursor = self.cursors.selections.primary().head;
        for word in checkable_words(&text) {
            let start = text[..word.start].chars().count();
            let len = text[word.clone()].chars().count();
            // The word that is being typed is not wrong yet.
            if block.start + start + len == cursor && self.cursors.selections.primary().is_empty() {
                continue;
            }
            if let Some(markdown) = content.markdown {
                use crate::formatting::markdown::{CODE, CODE_BLOCK, MARKER};
                let bytes = block.byte + word.start..block.byte + word.end;
                if markdown.segments_in(bytes).iter().any(|s| s.style.has(CODE | CODE_BLOCK | MARKER)) {
                    continue;
                }
            }
            if !misspelled(&text[word]) {
                continue;
            }
            let ((row, from), (last_row, to)) = (block.locate(start), block.locate(start + len - 1));
            if row != last_row {
                continue;
            }
            let (left, right) = (origin.x + block.x(row, from), origin.x + block.x(row, to + 1));
            let y = origin.y + block.row_span(row).1 - 2.5;
            let mut points = Vec::new();
            let mut x = left;
            while x <= right {
                points.push(pos2(x, y + if points.len() % 2 == 0 { 0.0 } else { 2.0 }));
                x += 2.0;
            }
            painter.add(Shape::line(points, Stroke::new(1.0, style.colors.spelling)));
        }
    }

    fn paint_cursor(
        &self,
        ui: &Ui,
        response: &Response,
        painter: &Painter,
        geometry: &Geometry,
        rect: Rect,
        style: &ViewStyle,
        blocks: &[(f32, Block)],
        focused: bool,
    ) {
        let place = |pos: usize| {
            let (top, block) = blocks
                .iter()
                .find(|(_, b)| b.start <= pos && (pos < b.end() || (pos == b.end() && b.len < super::layout::PART)))?;
            let (row, column) = block.locate(pos - block.start);
            let (y0, y1) = block.row_span(row);
            let origin = pos2(geometry.text.left() - self.scroll_x, geometry.text.top() + top);
            let x = block.x(row, column);
            let next = block.x(row, column + 1);
            let width = if next > x { next - x } else { style.space };
            Some(Rect::from_min_max(origin + vec2(x, y0), origin + vec2(x + width, y1)))
        };
        if let Some(Drag::Text { target: Some(target), .. }) = &self.drag
            && let Some(cell) = place(*target)
        {
            painter.vline(cell.left(), cell.y_range(), Stroke::new(2.0, style.colors.accent));
        }
        let ctx = ui.ctx();
        let (window_focused, now) = ctx.input(|i| (i.focused, i.time));
        if !focused || !window_focused {
            return;
        }
        let primary = self.cursors.selections.primary().head;
        let cursor = place(primary);
        if let Some(cell) = cursor {
            let cursor_rect = Rect::from_min_size(cell.min, vec2(1.0, cell.height()));
            ctx.output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    purpose: egui::IMEPurpose::Normal,
                    rect: rect.intersect(response.rect),
                    cursor_rect,
                    should_interrupt_composition: false,
                });
            });
            if !self.preedit.is_empty() {
                self.paint_preedit(painter, cell, style);
                return;
            }
        }
        // After a while without input the cursor stays on, so that an idle window needs no work.
        let since = now - self.last_input;
        if style.blink && since < 20.0 {
            const PHASE: f64 = 0.53;
            let phase = (since / PHASE) as u64;
            ctx.request_repaint_after_secs((PHASE * (phase + 1) as f64 - since) as f32 + 0.01);
            if phase % 2 == 1 {
                return;
            }
        }
        for selection in self.cursors.selections.list() {
            let Some(cell) = place(selection.head) else { continue };
            let color = style.colors.cursor;
            match style.cursor {
                CursorStyle::Bar => {
                    let width = (style.size / 12.0).clamp(1.0, 3.0).round();
                    painter.rect_filled(Rect::from_min_size(cell.min, vec2(width, cell.height())), 0.0, color);
                }
                CursorStyle::Block => {
                    painter.rect_filled(cell, 0.0, color.gamma_multiply(0.45));
                }
                CursorStyle::Underline => {
                    let line = Rect::from_min_max(pos2(cell.left(), cell.bottom() - 2.0), cell.max);
                    painter.rect_filled(line, 0.0, color);
                }
            }
        }
    }

    /// Text of an input method that is not part of the document yet.
    fn paint_preedit(&self, painter: &Painter, cell: Rect, style: &ViewStyle) {
        let font = FontId::new(style.size, FontFamily::Name(EDITOR_FONTS[0].into()));
        let galley = painter.layout_no_wrap(self.preedit.clone(), font, style.colors.editor_text);
        let area = Rect::from_min_size(cell.min, vec2(galley.size().x, cell.height()));
        painter.rect_filled(area, 0.0, style.colors.editor);
        painter.galley(pos2(cell.left(), cell.center().y - galley.size().y / 2.0), galley, style.colors.editor_text);
        painter.hline(area.x_range(), area.bottom() - 1.0, Stroke::new(1.0, style.colors.accent));
    }

    fn paint_bars(
        &self,
        ctx: &Context,
        painter: &Painter,
        geometry: &Geometry,
        style: &ViewStyle,
        layout: &Layout,
        hovered: bool,
    ) {
        let pointer = ctx.input(|i| i.pointer.hover_pos()).filter(|_| hovered);
        let paint = |handle: Rect, active: bool| {
            let near = active || pointer.is_some_and(|p| handle.expand(3.0).contains(p));
            let vertical = handle.height() > handle.width();
            let thin = if near { 3.0 } else { 4.5 };
            let handle = if vertical { handle.shrink2(vec2(thin, 2.0)) } else { handle.shrink2(vec2(2.0, thin)) };
            let color = if near { style.colors.scrollbar_hover } else { style.colors.scrollbar };
            painter.rect_filled(handle, 4.0, color);
        };
        let handle = self.handle_rect(layout, geometry.bar);
        if handle.is_positive() {
            paint(handle, matches!(self.drag, Some(Drag::Scrollbar { .. })));
        }
        if let Some(handle) = self.horizontal_handle(geometry, style) {
            paint(handle, matches!(self.drag, Some(Drag::HorizontalScrollbar { .. })));
        }
    }
}

/// Tells screen readers about the visible text and the selection.
fn accessible_text(
    ctx: &Context,
    response: &Response,
    geometry: &Geometry,
    blocks: &[(f32, Block)],
    selections: &Selections,
    scroll_x: f32,
) {
    if ctx.accesskit_node_builder(response.id, |_| ()).is_none() {
        return;
    }
    let Some((top, _)) = blocks.first() else { return };
    let text = blocks.iter().map(|(_, b)| b.galley.text()).collect::<Vec<_>>().join("\n");
    let galleys: Vec<_> = blocks.iter().map(|(_, b)| b.galley.clone()).collect();
    let job = Arc::new(LayoutJob { text, ..Default::default() });
    let galley = egui::Galley::concat(job, &galleys, ctx.pixels_per_point());
    // Parts of one line have no line ending between them in the document, but one in the joined text.
    let index = |pos: usize| {
        let mut at = 0;
        for (_, block) in blocks {
            if pos <= block.end() {
                return at + pos.saturating_sub(block.start);
            }
            at += block.len + 1;
        }
        at.saturating_sub(1)
    };
    let primary = selections.primary();
    let cursor = |pos: usize| egui::text::CCursor::new(index(pos));
    let range = egui::text::CCursorRange::two(cursor(primary.anchor), cursor(primary.head));
    let origin = pos2(geometry.text.left() - scroll_x, geometry.text.top() + top);
    egui::text_selection::accesskit_text::update_accesskit_for_text_widget(
        ctx,
        response.id,
        Some(range),
        egui::emath::TSTransform::from_translation(origin.to_vec2()),
        &galley,
    );
}

fn key_command(key: Key, modifiers: Modifiers) -> Option<EditCommand> {
    let (word, extend, alt) = (modifiers.command, modifiers.shift, modifiers.alt);
    let motion = match key {
        Key::ArrowLeft if word => Motion::WordLeft,
        Key::ArrowRight if word => Motion::WordRight,
        Key::ArrowLeft => Motion::Left,
        Key::ArrowRight => Motion::Right,
        Key::ArrowUp if !word => Motion::Up,
        Key::ArrowDown if !word => Motion::Down,
        Key::Home if word => Motion::DocumentStart,
        Key::End if word => Motion::DocumentEnd,
        Key::Home => Motion::LineStart,
        Key::End => Motion::LineEnd,
        Key::PageUp if !word => Motion::PageUp,
        Key::PageDown if !word => Motion::PageDown,
        Key::Enter if !alt => return Some(EditCommand::Newline),
        Key::Tab if !word && !alt => return Some(if extend { EditCommand::Outdent } else { EditCommand::Tab }),
        Key::Backspace if alt => return None,
        Key::Backspace if word => return Some(EditCommand::DeleteWordLeft),
        Key::Backspace => return Some(EditCommand::Backspace),
        Key::Delete if word => return Some(EditCommand::DeleteWordRight),
        // Shift+Delete is an old key for cutting and arrives as its own event.
        Key::Delete if !extend => return Some(EditCommand::Delete),
        Key::Escape => return Some(EditCommand::SingleCaret),
        _ => return None,
    };
    match (alt, extend) {
        (true, true) => Some(EditCommand::ExtendColumn(motion)),
        (true, false) => None,
        (false, true) => Some(EditCommand::Extend(motion)),
        (false, false) => Some(EditCommand::Move(motion)),
    }
}

/// The words that the spell checker looks at: no numbers, addresses or paths.
pub fn checkable_words(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut chunks = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        if c.is_whitespace() {
            if let Some(from) = start.take() {
                chunks.push(from..i);
            }
        } else {
            start = start.or(Some(i));
        }
    }
    chunks
        .into_iter()
        .filter(|chunk| {
            let chunk = &text[chunk.clone()];
            !(chunk.contains("://") || chunk.contains('@') || chunk.contains('\\') || chunk.starts_with("www."))
        })
        .flat_map(|chunk| {
            text[chunk.clone()]
                .unicode_word_indices()
                .map(move |(i, word)| chunk.start + i..chunk.start + i + word.len())
                .collect::<Vec<_>>()
        })
        .filter(|word| {
            let word = &text[word.clone()];
            word.chars().count() > 1
                && word.chars().all(|c| c.is_alphabetic() || c == '\'' || c == '’' || is_invisible(c))
        })
}

/// Line and column as shown in the status bar, both starting at one.
pub fn line_and_column(rope: &Rope, pos: usize) -> (usize, usize) {
    let line = rope.char_to_line(pos.min(rope.len_chars()));
    let text = rope.slice(line_start(rope, line)..pos.min(line_end(rope, line)).max(line_start(rope, line)));
    // Very long lines would take long to count exactly.
    let column = if text.len_chars() > 100_000 { text.len_chars() } else { text.to_string().graphemes(true).count() };
    (line + 1, column + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_for_the_spell_checker() {
        let text = "Don't check https://a.b/cde or C:\\tmp, x2 nor me@home. Größe!";
        let words: Vec<&str> = checkable_words(text).map(|r| &text[r]).collect();
        assert_eq!(words, ["Don't", "check", "or", "nor", "Größe"]);
    }

    #[test]
    fn columns_count_what_the_user_sees() {
        let rope = Rope::from_str("e\u{301}👨‍👩‍👧x\r\ny");
        assert_eq!(line_and_column(&rope, 8), (1, 4));
        assert_eq!(line_and_column(&rope, 11), (2, 2));
    }
}
