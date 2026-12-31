//! Everything that menus, buttons and keys can do.

use std::collections::BTreeMap;

use egui::{Event, Key, Modifiers};

use crate::i18n::t;

macro_rules! commands {
    ($($variant:ident $id:literal $keys:literal $scope:ident;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Command { $($variant),* }

        impl Command {
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            /// A stable name for the settings file.
            pub fn id(self) -> &'static str {
                match self { $(Self::$variant => $id),* }
            }

            fn default_keys(self) -> &'static str {
                match self { $(Self::$variant => $keys),* }
            }

            /// Commands for the text only react to keys while the editor has the focus.
            fn needs_editor(self) -> bool {
                match self { $(Self::$variant => stringify!($scope).len() == "text".len()),* }
            }

            pub fn label(self) -> &'static str {
                match self { $(Self::$variant => t(concat!("command.", $id))),* }
            }
        }
    };
}

commands! {
    NewTab "new-tab" "Ctrl+N" window;
    NewWindow "new-window" "Ctrl+Shift+N" window;
    Open "open" "Ctrl+O" window;
    Save "save" "Ctrl+S" window;
    SaveAs "save-as" "Ctrl+Shift+S" window;
    SaveAll "save-all" "Ctrl+Alt+S" window;
    Reload "reload" "" window;
    Reveal "reveal" "" window;
    CopyPath "copy-path" "" window;
    PageSetup "page-setup" "" window;
    Print "print" "Ctrl+P" window;
    CloseTab "close-tab" "Ctrl+W" window;
    CloseOthers "close-others" "" window;
    CloseRight "close-right" "" window;
    CloseAll "close-all" "" window;
    ReopenTab "reopen-tab" "Ctrl+Shift+T" window;
    RenameTab "rename-tab" "F2" window;
    PinTab "pin-tab" "" window;
    CloseWindow "close-window" "Ctrl+Shift+W" window;
    Exit "exit" "" window;
    NextTab "next-tab" "Ctrl+Tab" window;
    PreviousTab "previous-tab" "Ctrl+Shift+Tab" window;

    Undo "undo" "Ctrl+Z" text;
    Redo "redo" "Ctrl+Y" text;
    Cut "cut" "" text;
    Copy "copy" "" text;
    Paste "paste" "" text;
    Delete "delete" "" text;
    SelectAll "select-all" "Ctrl+A" text;
    SearchWeb "search-web" "Ctrl+E" text;
    Find "find" "Ctrl+F" window;
    FindNext "find-next" "F3" window;
    FindPrevious "find-previous" "Shift+F3" window;
    Replace "replace" "Ctrl+H" window;
    FindInFiles "find-in-files" "Ctrl+Shift+F" window;
    GoToLine "go-to-line" "Ctrl+G" window;
    DateTime "date-time" "F5" text;

    SelectLine "select-line" "Ctrl+L" text;
    SelectNext "select-next" "Ctrl+Shift+D" text;
    SelectOccurrences "select-occurrences" "Ctrl+Shift+L" text;
    CaretAbove "caret-above" "Ctrl+Alt+ArrowUp" text;
    CaretBelow "caret-below" "Ctrl+Alt+ArrowDown" text;

    DuplicateLine "duplicate-line" "Ctrl+D" text;
    DeleteLine "delete-line" "Ctrl+Shift+K" text;
    MoveLineUp "move-line-up" "Alt+ArrowUp" text;
    MoveLineDown "move-line-down" "Alt+ArrowDown" text;
    JoinLines "join-lines" "Ctrl+J" text;
    SplitLines "split-lines" "" text;
    TrimTrailing "trim-trailing" "" text;
    RemoveEmpty "remove-empty" "" text;
    RemoveDuplicates "remove-duplicates" "" text;
    SortAscending "sort-ascending" "" text;
    SortDescending "sort-descending" "" text;
    ReverseLines "reverse-lines" "" text;
    Indent "indent" "" text;
    Outdent "outdent" "" text;
    TabsToSpaces "tabs-to-spaces" "" text;
    SpacesToTabs "spaces-to-tabs" "" text;
    Uppercase "uppercase" "Ctrl+Shift+U" text;
    Lowercase "lowercase" "Ctrl+U" text;
    Capitalize "capitalize" "" text;

    Bold "bold" "Ctrl+B" text;
    Italic "italic" "Ctrl+I" text;
    Strikethrough "strikethrough" "Ctrl+Shift+X" text;
    InlineCode "inline-code" "" text;
    Heading0 "heading-0" "Ctrl+Alt+0" text;
    Heading1 "heading-1" "Ctrl+Alt+1" text;
    Heading2 "heading-2" "Ctrl+Alt+2" text;
    Heading3 "heading-3" "Ctrl+Alt+3" text;
    Heading4 "heading-4" "Ctrl+Alt+4" text;
    Heading5 "heading-5" "Ctrl+Alt+5" text;
    BulletList "bullet-list" "Ctrl+Shift+8" text;
    NumberedList "numbered-list" "Ctrl+Shift+7" text;
    TaskList "task-list" "Ctrl+Shift+9" text;
    Quote "quote" "" text;
    Link "link" "Ctrl+K" text;
    Table "table" "" text;
    ClearFormatting "clear-formatting" "Ctrl+Space" text;
    ToggleFormatted "toggle-formatted" "Ctrl+Shift+M" window;

    ZoomIn "zoom-in" "Ctrl+Plus" window;
    ZoomOut "zoom-out" "Ctrl+Minus" window;
    ZoomReset "zoom-reset" "Ctrl+0" window;
    WordWrap "word-wrap" "Alt+Z" window;
    LineNumbers "line-numbers" "" window;
    Whitespace "whitespace" "" window;
    ControlCharacters "control-characters" "" window;
    StatusBar "status-bar" "" window;
    Toolbar "toolbar" "" window;
    SplitRight "split-right" "Ctrl+Shift+E" window;
    SplitDown "split-down" "" window;
    Unsplit "unsplit" "" window;
    SyncScroll "sync-scroll" "" window;
    FocusOther "focus-other" "F6" window;
    AlwaysOnTop "always-on-top" "" window;
    Fullscreen "fullscreen" "F11" window;
    FocusMenu "focus-menu" "F10" window;

    MacroRecord "macro-record" "Ctrl+Shift+R" window;
    MacroPlay "macro-play" "Ctrl+Shift+P" text;
    MacroRepeat "macro-repeat" "" text;
    MacroSave "macro-save" "" window;
    AssistWrite "assist-write" "Ctrl+Q" text;
    AssistRewrite "assist-rewrite" "Ctrl+Alt+R" text;
    AssistSummarize "assist-summarize" "Ctrl+M" text;
    SpellCheck "spell-check" "F7" window;
    ThemeEditor "theme-editor" "" window;
    Settings "settings" "Ctrl+Comma" window;
    Website "website" "" window;
    Feedback "feedback" "" window;
    About "about" "" window;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

impl Keys {
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let key = Key::from_name(parts.pop()?)?;
        let mut keys = Self { ctrl: false, shift: false, alt: false, key };
        for part in parts {
            match part.to_lowercase().as_str() {
                "ctrl" => keys.ctrl = true,
                "shift" => keys.shift = true,
                "alt" => keys.alt = true,
                _ => return None,
            }
        }
        Some(keys)
    }

    pub fn from_event(key: Key, modifiers: Modifiers) -> Self {
        // `+` needs Shift on some keyboards and is on the number pad as well. `=` is the same key in English.
        let key = if key == Key::Equals && modifiers.command { Key::Plus } else { key };
        Self { ctrl: modifiers.command, shift: modifiers.shift && key != Key::Plus, alt: modifiers.alt, key }
    }

    /// The form for the settings file.
    pub fn to_text(self) -> String {
        self.join("Ctrl", "Shift", "Alt", self.key.name())
    }

    /// The form for menus, in the language of the user.
    pub fn label(self) -> String {
        let key = match self.key {
            Key::ArrowUp => "↑",
            Key::ArrowDown => "↓",
            Key::ArrowLeft => "←",
            Key::ArrowRight => "→",
            Key::Space => t("key.space"),
            key => key.symbol_or_name(),
        };
        self.join(t("key.ctrl"), t("key.shift"), "Alt", key)
    }

    fn join(self, ctrl: &str, shift: &str, alt: &str, key: &str) -> String {
        let mut parts = Vec::new();
        parts.extend(self.ctrl.then_some(ctrl));
        parts.extend(self.shift.then_some(shift));
        parts.extend(self.alt.then_some(alt));
        parts.push(key);
        parts.join("+")
    }
}

#[derive(Default)]
pub struct Keymap {
    list: Vec<(Keys, Command)>,
}

impl Keymap {
    pub fn new(own: &BTreeMap<String, String>) -> Self {
        let list = Command::ALL
            .iter()
            .filter_map(|command| {
                let keys = own.get(command.id()).map_or(command.default_keys(), String::as_str);
                Some((Keys::parse(keys)?, *command))
            })
            .collect();
        Self { list }
    }

    pub fn keys(&self, command: Command) -> Option<Keys> {
        self.list.iter().find(|(_, c)| *c == command).map(|(keys, _)| *keys)
    }

    pub fn command(&self, keys: Keys) -> Option<Command> {
        self.list.iter().find(|(k, _)| *k == keys).map(|(_, command)| *command)
    }

    /// The command for a pressed key, and whether the event has been used up.
    pub fn handle(&self, event: &Event, editor_has_focus: bool) -> Option<Command> {
        let Event::Key { key, pressed: true, modifiers, .. } = event else { return None };
        let keys = Keys::from_event(*key, *modifiers);
        // A second common key for the same thing.
        let keys = if keys == (Keys { ctrl: true, shift: true, alt: false, key: Key::Z }) {
            Keys { shift: false, key: Key::Y, ..keys }
        } else {
            keys
        };
        self.command(keys).filter(|c| editor_has_focus || !c.needs_editor())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_keys_are_valid_and_unique() {
        let mut seen: Vec<(Keys, Command)> = Vec::new();
        for command in Command::ALL {
            let text = command.default_keys();
            if text.is_empty() {
                continue;
            }
            let keys = Keys::parse(text).unwrap_or_else(|| panic!("{command:?}: {text}"));
            assert_eq!(Keys::parse(&keys.to_text()), Some(keys));
            assert!(!seen.iter().any(|(k, _)| *k == keys), "{command:?} uses {text} a second time");
            seen.push((keys, *command));
        }
    }

    #[test]
    fn own_keys_replace_or_remove_the_default() {
        let own = BTreeMap::from([("save".into(), "Alt+F2".into()), ("open".into(), String::new())]);
        let map = Keymap::new(&own);
        assert_eq!(map.keys(Command::Save).unwrap().to_text(), "Alt+F2");
        assert_eq!(map.keys(Command::Open), None);
        assert_eq!(map.command(Keys::parse("Ctrl+S").unwrap()), None);
    }

    #[test]
    fn commands_for_text_need_the_editor() {
        let map = Keymap::new(&BTreeMap::new());
        let press = |key, modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        let all = press(Key::A, Modifiers::COMMAND);
        assert_eq!((map.handle(&all, true), map.handle(&all, false)), (Some(Command::SelectAll), None));
        assert_eq!(map.handle(&press(Key::S, Modifiers::COMMAND), false), Some(Command::Save));
        assert_eq!(map.handle(&press(Key::Equals, Modifiers::COMMAND), false), Some(Command::ZoomIn));
        assert_eq!(map.handle(&press(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT), true), Some(Command::Redo));
    }
}
