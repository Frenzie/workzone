//! Colours for every screen element (classic attribute bytes: background nibble, foreground nibble).

use crate::screen::Style;

#[derive(Clone, Debug)]
pub struct Theme {
    pub desktop: Style,
    pub menubar: Style,
    pub menubar_hot: Style,
    pub menubar_sel: Style,
    pub menu: Style,
    pub menu_hot: Style,
    pub menu_sel: Style,
    pub menu_sel_hot: Style,
    pub menu_disabled: Style,
    pub dialog: Style,
    pub dialog_hot: Style,
    pub dialog_title: Style,
    pub field: Style,
    pub field_focus: Style,
    pub list_sel: Style,
    pub list_sel_focus: Style,
    pub button: Style,
    pub button_focus: Style,
    pub status: Style,
    pub message: Style,
    pub win_frame: Style,
    pub win_frame_inactive: Style,
    pub win_title: Style,
    pub win_double: bool,
    pub text: Style,
    pub text_sel: Style,
    pub ruler: Style,
    pub cell_cursor: Style,
    pub header: Style,
    pub scrollbar: Style,
    pub formula_bar: Style,
    pub scroll_thumb: Style,
    pub win_title_inactive: Style,
}

impl Theme {
    pub fn default() -> Theme {
        Theme::colour()
    }

    /// The colour set the original uses on a colour display.
    pub fn colour() -> Theme {
        Theme {
            desktop: Style::dos(0xbc),
            menubar: Style::dos(0x70),
            menubar_hot: Style::dos(0x7f),
            menubar_sel: Style::dos(0x07),
            menu: Style::dos(0x70),
            menu_hot: Style::dos(0x7f),
            menu_sel: Style::dos(0x07),
            menu_sel_hot: Style::dos(0x0f),
            menu_disabled: Style::dos(0x78),
            dialog: Style::dos(0x70),
            dialog_hot: Style::dos(0x7f),
            dialog_title: Style::dos(0x70),
            field: Style::dos(0x70),
            field_focus: Style::dos(0x07),
            list_sel: Style::dos(0x78),
            list_sel_focus: Style::dos(0x07),
            button: Style::dos(0x70),
            button_focus: Style::dos(0x7f),
            status: Style::dos(0x70),
            message: Style::dos(0x30),
            win_frame: Style::dos(0x50),
            win_frame_inactive: Style::dos(0xA0),
            win_title: Style::dos(0x20),
            win_double: true,
            text: Style::dos(0x17),
            text_sel: Style::dos(0x30),
            ruler: Style::dos(0x57),
            cell_cursor: Style::dos(0x30),
            header: Style::dos(0x57),
            scrollbar: Style::dos(0x50),
            formula_bar: Style::dos(0x30),
            scroll_thumb: Style::dos(0x07),
            win_title_inactive: Style::dos(0xA0),
        }
    }

    /// Black-and-white set (for monochrome displays or by choice).
    pub fn mono() -> Theme {
        let n = Style::dos(0x07);
        let r = Style::dos(0x70);
        let b = Style::dos(0x0f);
        Theme {
            desktop: n,
            menubar: r,
            menubar_hot: Style::dos(0x7f),
            menubar_sel: b,
            menu: r,
            menu_hot: Style::dos(0x7f),
            menu_sel: b,
            menu_sel_hot: b,
            menu_disabled: Style::dos(0x78),
            dialog: r,
            dialog_hot: Style::dos(0x7f),
            dialog_title: r,
            field: r,
            field_focus: b,
            list_sel: n,
            list_sel_focus: b,
            button: r,
            button_focus: Style::dos(0x7f),
            status: r,
            message: r,
            win_frame: n,
            win_frame_inactive: n,
            win_title: r,
            win_double: true,
            text: n,
            text_sel: r,
            ruler: n,
            cell_cursor: r,
            header: n,
            scrollbar: n,
            formula_bar: r,
            scroll_thumb: n,
            win_title_inactive: n,
        }
    }
}
