//! The Create New Symbol dialog (Ctrl+F8, #655): creates an empty symbol in the Library with a
//! chosen name, type and folder, and opens it for editing via `library.new_symbol`.

use crate::interface::EditorUi as _;
use crate::a11y::Named;
use crate::app::App;
use crate::theme::{FORM_LABEL_DOCK, form_row};
use anicraft_engine::doc::{FolderId, LibraryEntry, LibraryItem, SymbolId, SymbolKind};
use egui::Key;
use serde_json::json;

/// The dialog while it is open.
pub struct NewSymbolDialog {
    pub name: String,
    pub kind: SymbolKind,
    pub folder: Option<FolderId>,
    pub error: Option<String>,
    /// The name field takes the keyboard on the first frame.
    focus: bool,
}

// The types in the order, and with the remembered choice, of Convert to Symbol (#419): the
// two dialogs ask the same question.
use crate::convert_symbol::{KINDS, folder_label, kind_key};

/// Opens the dialog at the top level of the Library with the next free "Symbol n".
pub fn open(app: &mut App) {
    open_in(app, None);
}

/// Opens the dialog targeting `folder`, prefilled with the next free "Symbol n" there.
pub fn open_in(app: &mut App, folder: Option<FolderId>) {
    app.playing = false;
    let folder = folder.filter(|f| app.s.doc.folder(*f).is_some());
    let name = app.s.doc.numbered_name(folder, "Symbol", app.s.doc.library.len() + 1); // i18n-exempt: a new symbol's default name is document text, as the engine gives it
    app.new_symbol = Some(NewSymbolDialog { name, kind: app.convert_last.kind, folder, error: None, focus: true });
}

pub fn window(app: &mut App, ctx: &egui::Context) {
    let Some(d) = &mut app.new_symbol else { return };
    let doc = &app.s.doc;
    if d.folder.is_some_and(|f| doc.folder(f).is_none()) {
        d.folder = None;
    }
    let mut folders: Vec<(FolderId, String)> = doc.library_tree.folders.iter().map(|f| (f.id, doc.entry_path(LibraryEntry::Folder(f.id)))).collect();
    folders.sort_by_key(|(_, p)| p.to_lowercase());
    let (mut submit, mut cancel) = (false, false);
    let title = tr!("Create New Symbol");
    let shown = crate::windows::new(ctx, title)
        .id(egui::Id::unique("new_symbol"))
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, -80.0])
        .show(ctx, |ui| {
            ui.set_min_width(360.0);
            form_row(ui, FORM_LABEL_DOCK, tr!("Name"), |ui| {
                let r = ui.add(crate::interface::Input::new(&mut d.name).desired_width(f32::INFINITY).name(tr!("Name")).focus_selected_once(d.focus));
                d.focus &= !crate::interface::holds_focus(&r);
                if r.changed() {
                    d.error = None;
                }
                if crate::interface::entered(&r) {
                    submit = true;
                }
            });
            form_row(ui, FORM_LABEL_DOCK, tr!("Type"), |ui| {
                crate::interface::Picker::new("new_symbol_kind")
                    .width(200.0)
                    .selected_text(crate::panels::symbol_kind_label(d.kind))
                    .show_ui(ui, |ui| {
                        for k in KINDS {
                            if ui.choice(d.kind == k, crate::panels::symbol_kind_label(k)).clicked() {
                                d.kind = k;
                            }
                        }
                    })
                    .response
                    .set_name(tr!("Type"));
            });
            form_row(ui, FORM_LABEL_DOCK, tr!("Folder"), |ui| {
                crate::interface::Picker::new("new_symbol_folder")
                    .width(200.0)
                    .selected_text(folder_label(doc, d.folder))
                    .show_ui(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                            if ui.choice(d.folder.is_none(), tr!("Library (top level)")).clicked() {
                                d.folder = None;
                                d.error = None;
                            }
                            for (f, path) in &folders {
                                if ui.choice(d.folder == Some(*f), path.as_str()).clicked() {
                                    d.folder = Some(*f);
                                    d.error = None;
                                }
                            }
                        });
                    })
                    .response
                    .on_hover_text(tr!("The Library folder the new symbol goes into"))
                    .set_name(tr!("Folder"));
            });
            if let Some(err) = &d.error {
                crate::interface::error_notice(ui, err, false);
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.action(tr!("OK")).clicked() {
                    submit = true;
                }
                if ui.action(tr!("Cancel")).clicked() {
                    cancel = true;
                }
            });
        });
    crate::a11y::name_title_bar(&shown, title);
    if !crate::interface::any_popup_open(ctx) {
        if !cancel && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            cancel = true;
        } else if !submit && !cancel && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter)) {
            submit = true;
        }
    }
    if submit {
        accept(app);
    } else if cancel {
        app.new_symbol = None;
    }
}

/// OK: runs `library.new_symbol` and closes the dialog on success; on refusal keeps it open with
/// the error shown.
fn accept(app: &mut App) {
    let Some((name, kind, folder)) = app.new_symbol.as_ref().map(|d| (d.name.clone(), d.kind, d.folder)) else { return };
    let params = json!({"name": name, "kind": kind_key(kind), "folder": folder.map(|f| f.0), "edit": true});
    if let Some(v) = app.run("library.new_symbol", params) {
        app.new_symbol = None;
        if let Some(f) = folder {
            app.library.expanded.extend(app.s.doc.folder_chain(f));
        }
        if let Some(id) = v["symbol"].as_u64() {
            let item = LibraryItem::Symbol(SymbolId(id));
            app.library_sel = Some(item);
            app.library.sel = vec![LibraryEntry::Item(item)];
        }
        let created = v["name"].as_str().unwrap_or("");
        app.status_ok(tr!("Created symbol “{name}” — {undo} to undo", name = created, undo = app.undo_key()));
    } else if let Some(d) = app.new_symbol.as_mut() {
        d.error = app.status.as_ref().map(|s| s.text.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anicraft_engine::Session;
    use anicraft_engine::doc::sample;

    fn app(ctx: &egui::Context) -> App {
        App::with_context(ctx, Session::new(sample::demo()), Some(std::path::PathBuf::from("unused.png")))
    }

    #[test]
    fn menu_and_shortcut_open_the_dialog_and_ok_creates_the_symbol() {
        let ctx = egui::Context::default();
        let mut app = app(&ctx);
        let before = app.s.doc.library.len();
        // Ctrl+F8 opens the dialog.
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            events: vec![egui::Event::Key { key: Key::F8, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND }],
            ..Default::default()
        };
        let mut out = ctx.run_ui(input.clone(), |ui| app.frame(ui));
        out.textures_delta.clear();
        let d = app.new_symbol.as_ref().expect("Ctrl+F8 opens the dialog");
        assert!(app.modal_open());
        assert_eq!(d.kind, app.convert_last.kind, "the type Convert to Symbol last used");
        assert!(d.name.starts_with("Symbol "));

        // Escape closes it without changing the document.
        input.events = vec![egui::Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }];
        let mut out = ctx.run_ui(input, |ui| window(&mut app, ui.ctx()));
        out.textures_delta.clear();
        assert!(app.new_symbol.is_none());
        assert_eq!(app.s.doc.library.len(), before);

        // Menu action opens it; an invalid name is refused and keeps the dialog open with an error.
        app.invoke("library.new_symbol");
        if let Some(d) = app.new_symbol.as_mut() {
            d.name = "   ".into();
        }
        accept(&mut app);
        assert!(app.new_symbol.as_ref().is_some_and(|d| d.error.is_some()));
        assert_eq!(app.s.doc.library.len(), before);

        // OK with a valid name and type creates the empty symbol and enters it.
        if let Some(d) = app.new_symbol.as_mut() {
            d.name = "Hero".into();
            d.kind = SymbolKind::Button;
        }
        accept(&mut app);
        assert!(app.new_symbol.is_none());
        assert_eq!(app.s.doc.library.len(), before + 1);
        let sym = app.s.doc.library.iter().find(|s| s.name == "Hero").expect("created");
        assert_eq!(sym.kind, SymbolKind::Button);
        assert_eq!(app.s.editing_symbol(), Some(sym.id));
    }

    /// The Name field opens with its text selected. Enter creates the symbol. Escape cancels the dialog.
    #[test]
    fn the_name_opens_selected_so_typing_replaces_it_and_escape_from_it_cancels() {
        let ctx = egui::Context::default();
        let mut app = app(&ctx);
        let before = app.s.doc.library.len();
        let screen = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0)));
        let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        let pass = |app: &mut App, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: screen, events, ..Default::default() }, |ui| window(app, ui.ctx()));
            out.textures_delta.clear();
        };
        app.invoke("library.new_symbol");
        let offered = app.new_symbol.as_ref().expect("the dialog opens").name.clone();
        assert!(!offered.is_empty());
        for _ in 0..3 {
            pass(&mut app, Vec::new());
        }
        let id = ctx.memory(|m| m.focused()).expect("the Name field holds the keyboard");
        let state = egui::TextEdit::load_state(&ctx, id).expect("the Name field's text state");
        let range = state.cursor.char_range().expect("the Name field has a selection");
        let (a, b) = (range.primary.index, range.secondary.index);
        assert_eq!(
            (a.min(b), a.max(b)),
            (egui::text::CharIndex(0), egui::text::CharIndex(offered.chars().count())),
            "the whole name {offered:?} is selected"
        );
        assert!(app.new_symbol.as_ref().is_some_and(|d| !d.focus), "the one-shot focus flag is spent once the field holds the keyboard");
        pass(&mut app, vec![egui::Event::Text("Hero".into())]);
        pass(&mut app, vec![key(Key::Enter)]);
        assert!(app.new_symbol.is_none(), "Enter in the Name field creates the symbol and closes the dialog");
        assert!(app.s.doc.library.iter().any(|s| s.name == "Hero"), "typing replaced the selected name");
        assert!(!app.s.doc.library.iter().any(|s| s.name == "Hero".to_owned() + &offered), "the offered name was replaced, not added to");
        assert_eq!(app.s.doc.library.len(), before + 1);

        app.invoke("library.new_symbol");
        for _ in 0..3 {
            pass(&mut app, Vec::new());
        }
        assert!(ctx.memory(|m| m.focused()).is_some(), "the Name field holds the keyboard again");
        pass(&mut app, vec![key(Key::Escape)]);
        assert!(app.new_symbol.is_none(), "Escape from the focused Name field cancels the dialog");
        assert_eq!(app.s.doc.library.len(), before + 1, "a cancelled dialog creates nothing");
    }

    #[test]
    fn picker_enter_escape_and_edit_menu_do_not_submit_or_cancel_new_symbol_dialog() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_context(&ctx, anicraft_engine::Session::default(), None);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
        let pass = |app: &mut App, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| app.frame(ui));
            out.textures_delta.clear();
            out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default()
        };
        let key_tap = |key| {
            vec![
                egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE },
                egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::NONE },
            ]
        };
        let click_at = |pos, button| {
            (
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton { pos, button, pressed: true, modifiers: egui::Modifiers::NONE },
                ],
                vec![egui::Event::PointerButton { pos, button, pressed: false, modifiers: egui::Modifiers::NONE }],
            )
        };
        let center_of = |nodes: &[(egui::accesskit::NodeId, egui::accesskit::Node)], label: &str| {
            let b = nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label))
                .and_then(|(_, n)| n.bounds())
                .unwrap_or_else(|| panic!("missing {label:?}"));
            egui::pos2(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32)
        };

        app.invoke("library.new_symbol");
        let mut nodes = Vec::new();
        for _ in 0..3 {
            nodes = pass(&mut app, Vec::new());
        }
        let initial_kind = app.new_symbol.as_ref().expect("dialog open").kind;
        let picker_pos = center_of(&nodes, "Type");

        // Open Type picker and press Escape: closes only the picker, keeping the dialog open.
        let (down, up) = click_at(picker_pos, egui::PointerButton::Primary);
        pass(&mut app, down);
        pass(&mut app, up);
        pass(&mut app, Vec::new());
        assert!(egui::Popup::is_any_open(&ctx), "Type picker opened");
        pass(&mut app, key_tap(Key::Escape));
        pass(&mut app, Vec::new());
        assert!(!egui::Popup::is_any_open(&ctx), "Escape closed the Type picker");
        assert!(app.new_symbol.is_some(), "closing the Type picker with Escape must keep Create New Symbol open");

        // Re-open Type picker, step into the list and to the next kind, confirm with Enter: changes kind and keeps dialog open.
        let (down, up) = click_at(picker_pos, egui::PointerButton::Primary);
        pass(&mut app, down);
        pass(&mut app, up);
        pass(&mut app, Vec::new());
        assert!(egui::Popup::is_any_open(&ctx), "Type picker re-opened");
        pass(&mut app, key_tap(Key::ArrowDown));
        pass(&mut app, Vec::new());
        pass(&mut app, key_tap(Key::ArrowDown));
        pass(&mut app, Vec::new());
        pass(&mut app, key_tap(Key::Enter));
        pass(&mut app, Vec::new());
        assert!(!egui::Popup::is_any_open(&ctx), "Enter closed the Type picker");
        let after_kind = app.new_symbol.as_ref().expect("confirming Type picker with Enter must keep Create New Symbol open").kind;
        assert_ne!(after_kind, initial_kind, "ArrowDown + Enter selected a different symbol type");

        // Right-clicking the Name field opens Craft's EditMenu; Escape closes only EditMenu.
        let name_pos = center_of(&nodes, "Name");
        let (down, up) = click_at(name_pos, egui::PointerButton::Secondary);
        pass(&mut app, down);
        pass(&mut app, up);
        pass(&mut app, Vec::new());
        assert!(crate::interface::overlay_open(&ctx), "Name field EditMenu opened");
        pass(&mut app, key_tap(Key::Escape));
        pass(&mut app, Vec::new());
        assert!(!crate::interface::overlay_open(&ctx), "Escape closed Name field EditMenu");
        assert!(app.new_symbol.is_some(), "closing EditMenu with Escape must keep Create New Symbol open");
    }
}
