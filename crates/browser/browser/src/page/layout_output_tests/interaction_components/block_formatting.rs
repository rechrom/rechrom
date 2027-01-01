//! The two command families must borrow one installed paragraph walker.
use super::{
    editor_commands::{eval, send, with_rich_commands},
    Page,
};
use crate::{
    BlockFormattingContext, BlockFormattingEngine, BlockFormattingResult, EditorCommandEngine,
    IBlockFormattingEngine,
};
use std::{cell::Cell, rc::Rc};

#[derive(Default)]
struct Trace {
    calls: Cell<usize>,
    skip: Cell<bool>,
}

struct Blocks(Rc<Trace>);
impl IBlockFormattingEngine for Blocks {
    fn Apply(&self, context: BlockFormattingContext<'_>) -> BlockFormattingResult {
        self.0.calls.set(self.0.calls.get() + 1);
        if self.0.skip.get() {
            return Ok(());
        }
        BlockFormattingEngine.Apply(context)
    }
}

fn with_blocks(test: impl FnOnce(&mut Page, &Trace)) {
    let trace = Rc::new(Trace::default());
    let commands = EditorCommandEngine::new(
        Box::new(crate::ClipboardCommandEngine),
        Box::new(crate::StyleCommandEngine),
        Box::new(Blocks(trace.clone())),
        Box::new(crate::ListCommandEngine),
        Box::new(crate::FormatCommandEngine),
        Box::new(crate::FragmentCommandEngine),
        Box::new(crate::MoveCommandEngine),
        Box::new(crate::SelectionCommandEngine),
        Box::new(crate::DeleteCommandEngine),
        Box::new(crate::TypingCommandEngine),
        Box::new(crate::HistoryCommandEngine::default()),
    );
    with_rich_commands(commands, |page| test(page, &trace));
    assert_eq!(Rc::strong_count(&trace), 1);
}

#[test]
fn queries_invalid_tags_and_cancellation_skip_the_shared_walk() {
    crate::test_thread::run(|| {
        with_blocks(|page, trace| {
            eval(
                page,
                "window.before = field.innerHTML;
                check(document.queryCommandValue('formatBlock') === 'p','paragraph');
                check(!document.queryCommandState('insertOrderedList'),'list');
                check(!document.execCommand('formatBlock',false,'span'),'invalid');
                window.seen = [];
                field.addEventListener('beforeinput',e=>{
                    seen.push(e.inputType);
                    e.preventDefault();
                },{once:true});",
            );
            send(page, "Indent");
            assert_eq!(trace.calls.get(), 0);
            eval(page, "check(seen.join() === 'formatIndent','event '+seen);
                check(field.innerHTML === before && !document.queryCommandEnabled('undo'),'cancel');");
            trace.skip.set(true);
            eval(page, "check(!document.execCommand('formatBlock',false,'h2'),'decline');
                check(field.innerHTML === before && !document.queryCommandEnabled('undo'),'no fallback');");
            assert_eq!(trace.calls.get(), 1);
        });
    });
}

#[test]
fn format_indent_and_outdent_reuse_the_instance_without_reentering_it_on_undo() {
    crate::test_thread::run(|| {
        with_blocks(|page, trace| {
            eval(
                page,
                "window.before = field.innerHTML;
                check(document.execCommand('formatBlock',false,'h2'),'heading');
                check(field.firstChild.tagName === 'H2','target');
                check(document.execCommand('undo') && field.innerHTML === before,'undo format');",
            );
            assert_eq!(trace.calls.get(), 1);
            send(page, "Indent");
            eval(
                page,
                "check(field.querySelector('blockquote').textContent === 'hello','indent');
                window.indented = field.innerHTML;",
            );
            assert_eq!(trace.calls.get(), 2);
            eval(
                page,
                "check(document.execCommand('outdent'),'outdent');
                check(!field.querySelector('blockquote'),'unquote');
                check(document.execCommand('undo') && field.innerHTML === indented,'undo outdent');
                check(document.execCommand('undo') && field.innerHTML === before,'undo indent');",
            );
            assert_eq!(trace.calls.get(), 3);
        });
    });
}

#[test]
fn one_walk_formats_a_multi_paragraph_range_as_one_undoable_edit() {
    crate::test_thread::run(|| {
        with_blocks(|page, trace| {
            eval(page, "window.before = field.innerHTML;
                window.range = document.createRange();
                range.setStart(field.firstChild.firstChild,1);
                range.setEnd(field.lastChild.firstChild,3);
                getSelection().removeAllRanges();
                getSelection().addRange(range);
                check(document.execCommand('formatBlock',false,'h3'),'range');
                check(field.firstChild.tagName === 'H3' && field.lastChild.tagName === 'H3','headings');
                check(document.execCommand('undo') && field.innerHTML === before,'restore both');
                check(!document.queryCommandEnabled('undo'),'single undo');");
            assert_eq!(trace.calls.get(), 1);
        });
    });
}

#[test]
fn backward_range_ending_at_the_next_paragraph_start_formats_only_the_first_block() {
    crate::test_thread::run(|| {
        with_blocks(|page, trace| {
            eval(
                page,
                "window.before = field.innerHTML;
                getSelection().setBaseAndExtent(field.lastChild.firstChild, 0, field.firstChild.firstChild, 1);
                check(document.execCommand('formatBlock',false,'h3'),'format backward range');
                check(field.firstChild.tagName === 'H3' && field.lastChild.tagName === 'P',
                    'exclude trailing paragraph '+field.innerHTML);
                check(document.execCommand('undo') && field.innerHTML === before,'restore both');
                check(!document.queryCommandEnabled('undo'),'single undo');",
            );
            assert_eq!(trace.calls.get(), 1);
        });
    });
}
