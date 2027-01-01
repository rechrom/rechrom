//! Observe the selected style child through real Document and widget inputs.
use super::{
    editor_commands::{eval, send, with_rich_commands},
    *,
};
use crate::{
    ClipboardCommandEngine, EditingCommandType as Command, EditingTriState as State,
    EditorCommandEngine, EditorCommandError as Error, EditorCommandSource as Source,
    IStyleCommandEngine, StyleCommandContext, StyleCommandEngine,
};

#[derive(Default)]
struct Trace {
    state: RefCell<Vec<Command>>,
    value: RefCell<Vec<Command>>,
    edits: RefCell<Vec<(Command, Source, String)>>,
}

struct Styles(Rc<Trace>);
impl IStyleCommandEngine for Styles {
    fn State(&self, ctx: &StyleCommandContext<'_>) -> Result<State, Error> {
        self.0.state.borrow_mut().push(ctx.Command());
        Ok(State::kMixed)
    }
    fn Value(&self, ctx: &StyleCommandContext<'_>) -> Result<String, Error> {
        self.0.value.borrow_mut().push(ctx.Command());
        Ok("injected".into())
    }
    fn Execute(&self, ctx: &StyleCommandContext<'_>, value: &str) -> Result<bool, Error> {
        self.0
            .edits
            .borrow_mut()
            .push((ctx.Command(), ctx.source, value.into()));
        Ok(ctx.Command() != Command::Italic)
    }
}

fn with_styles(style: Box<dyn IStyleCommandEngine>, test: impl FnOnce(&mut Page)) {
    with_rich_commands(
        EditorCommandEngine::new(
            Box::new(ClipboardCommandEngine),
            style,
            Box::new(crate::BlockFormattingEngine),
            Box::new(crate::ListCommandEngine),
            Box::new(crate::FormatCommandEngine),
            Box::new(crate::FragmentCommandEngine),
            Box::new(crate::MoveCommandEngine),
            Box::new(crate::SelectionCommandEngine),
            Box::new(crate::DeleteCommandEngine),
            Box::new(crate::TypingCommandEngine),
            Box::new(crate::HistoryCommandEngine::default()),
        ),
        test,
    );
}

#[test]
fn document_and_widget_share_style_child_without_stealing_structural_commands() {
    crate::test_thread::run(|| {
        let trace = Rc::new(Trace::default());
        with_styles(Box::new(Styles(trace.clone())), |page| {
            eval(
                page,
                "check(document.queryCommandIndeterm('bold'), 'mixed');
                check(document.queryCommandValue('foreColor') === 'injected', 'value');
                check(document.queryCommandValue('justifyRight') === 'injected','alignment');
                check(!document.queryCommandState('insertOrderedList'), 'list');
                check(document.queryCommandValue('formatBlock') === 'p', 'block');
                check(!document.execCommand('italic'), 'refused');
                check(document.execCommand('fontName', false, 'Family'), 'accepted');
                check(document.execCommand('justifyCenter'), 'paragraph');
                check(document.execCommand('styleWithCSS', false, 'false'), 'configuration');",
            );
            send(page, "Bold");
            send(page, "ToggleBold");
            assert_eq!(trace.state.take(), [Command::Bold]);
            assert_eq!(
                trace.value.take(),
                [Command::ForeColor, Command::JustifyRight]
            );
            assert_eq!(
                trace.edits.take(),
                [
                    (Command::Italic, Source::kDom, String::new()),
                    (Command::FontName, Source::kDom, "Family".into()),
                    (Command::JustifyCenter, Source::kDom, String::new()),
                    (Command::StyleWithCss, Source::kDom, "false".into()),
                    (Command::Bold, Source::kMenuOrKeyBinding, String::new()),
                    (
                        Command::ToggleBold,
                        Source::kMenuOrKeyBinding,
                        String::new()
                    )
                ]
            );
        });
        assert_eq!(Rc::strong_count(&trace), 1);
    });
}

#[test]
fn canceled_widget_formatting_never_reaches_the_style_child() {
    crate::test_thread::run(|| {
        let trace = Rc::new(Trace::default());
        with_styles(Box::new(Styles(trace.clone())), |page| {
            eval(page,"window.seen = [];
                 field.addEventListener('beforeinput', e => {seen.push(e.inputType); e.preventDefault()});");
            send(page, "Bold");
            assert!(trace.edits.borrow().is_empty());
            eval(
                page,
                "check(seen.join(',') === 'formatBold', 'events ' + JSON.stringify(seen));
                check(document.execCommand('bold'), 'dom')",
            );
            assert_eq!(
                trace.edits.take(),
                [(Command::Bold, Source::kDom, String::new())]
            );
        });
    });
}

#[test]
fn native_alignment_formats_the_selected_paragraph_and_undo_restores_it() {
    crate::test_thread::run(|| {
        with_styles(Box::new(StyleCommandEngine), |page| {
            eval(
                page,
                "check(document.execCommand('justifyCenter'), 'center');
            check(document.queryCommandValue('justifyCenter') === 'center', 'value');
            check(document.queryCommandState('justifyCenter'), 'state');
            check(!field.lastChild.getAttribute('style'), 'unselected paragraph');
            check(document.execCommand('undo'), 'undo');
            check(!document.queryCommandState('justifyCenter'), 'restored');
            check(field.textContent === 'helloworld', 'text');",
            );
        })
    });
}

#[test]
fn binding_alias_uses_native_alignment_without_exposing_it_to_dom() {
    crate::test_thread::run(|| {
        with_styles(Box::new(StyleCommandEngine), |page| {
            eval(
                page,
                "check(!document.queryCommandSupported('alignRight'), 'binding only');
                 check(!document.execCommand('alignRight'), 'dom refused');",
            );
            send(page, "AlignRight");
            eval(
                page,
                "check(document.queryCommandState('justifyRight'), 'alignment');
                 check(document.queryCommandValue('justifyRight') === 'right', 'value');
                 check(document.execCommand('undo'), 'undo');
                 check(!document.queryCommandState('justifyRight'), 'restored');",
            );
        });
    });
}
