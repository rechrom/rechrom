use super::{
    drop_editing::drop_at_end,
    editor_commands::{eval, with_command_page},
    Page,
};
use crate::{
    FragmentInsertionContext, FragmentInsertionEngine, FragmentPreparationContext,
    FragmentPreparationEngine, IFragmentInsertionEngine, IFragmentPreparationEngine,
    INbspNormalizationEngine, ISmartReplaceEngine, NbspNormalizationEngine, ReplacementFragment,
    ReplacementRange, ReplacementResult, SelectionReplacementEngine, SmartReplaceEngine,
    StructuralCommand,
};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Trace {
    replacements: std::cell::Cell<usize>,
    skip: std::cell::Cell<bool>,
    whitespace: RefCell<Vec<&'static str>>,
    preserve: std::cell::Cell<bool>,
    prepared: RefCell<Vec<u64>>,
    inserted: RefCell<Vec<(u64, bool, String)>>,
}
struct Replace(Rc<Trace>, SelectionReplacementEngine);
impl crate::ISelectionReplacementEngine for Replace {
    fn Replace(
        &self,
        source: &FragmentPreparationContext<'_, '_, '_>,
        target: &FragmentInsertionContext<'_>,
    ) -> ReplacementResult<crate::ReplacementText> {
        self.0.replacements.set(self.0.replacements.get() + 1);
        if self.0.skip.get() {
            return Err(crate::ReplacementAborted);
        }
        self.1.Replace(source, target)
    }
}
struct Prepare(Rc<Trace>);
impl IFragmentPreparationEngine for Prepare {
    fn Prepare(
        &self,
        source: &FragmentPreparationContext<'_, '_, '_>,
    ) -> ReplacementResult<ReplacementFragment> {
        let fragment = FragmentPreparationEngine.Prepare(source)?;
        self.0.prepared.borrow_mut().push(fragment.root);
        Ok(fragment)
    }
}
struct Spacing(Rc<Trace>);
impl ISmartReplaceEngine for Spacing {
    fn AddSpaces(
        &self,
        command: &StructuralCommand,
        range: &mut ReplacementRange,
    ) -> ReplacementResult {
        self.0.whitespace.borrow_mut().push("space");
        if self.0.preserve.get() {
            return Ok(());
        }
        SmartReplaceEngine.AddSpaces(command, range)
    }
}

struct Normalize(Rc<Trace>);
impl INbspNormalizationEngine for Normalize {
    fn Normalize(
        &self,
        command: &StructuralCommand,
        range: &ReplacementRange,
    ) -> ReplacementResult {
        self.0.whitespace.borrow_mut().push("normalize");
        NbspNormalizationEngine.Normalize(command, range)
    }
}

struct Insert(Rc<Trace>, FragmentInsertionEngine);
impl IFragmentInsertionEngine for Insert {
    fn Insert(
        &self,
        target: &FragmentInsertionContext<'_>,
        fragment: &ReplacementFragment,
    ) -> ReplacementResult {
        self.0.inserted.borrow_mut().push((
            fragment.root,
            target.options.moving_paragraph,
            format!("{:?}", target.input_type),
        ));
        self.1.Insert(target, fragment)
    }
}

fn with_replacement(test: impl FnOnce(&mut Page, &Trace)) {
    let trace = Rc::new(Trace::default());
    let editor = crate::EditingEngine::new(
        Box::new(crate::EditorKeyboardEngine::default()),
        Box::new(crate::InputMethodEngine::default()),
        Box::new(crate::TextInputEngine::default()),
        Box::new(crate::EditorCommandEngine::default()),
        Box::new(crate::DragEditEngine),
        Box::new(crate::ControlInsertionEngine),
        Box::new(Replace(
            trace.clone(),
            SelectionReplacementEngine::new(
                Box::new(Prepare(trace.clone())),
                Box::new(Insert(
                    trace.clone(),
                    FragmentInsertionEngine::new(
                        Box::new(Spacing(trace.clone())),
                        Box::new(Normalize(trace.clone())),
                    ),
                )),
            ),
        )),
        Box::new(crate::SelectionDeletionEngine),
        Box::new(crate::ApplyStyleEngine),
        Box::new(crate::MarkupExportEngine),
        Box::new(crate::MarkupImportEngine),
        Box::new(crate::ParagraphMoveEngine),
        Box::new(crate::WhitespaceRebalanceEngine),
        Box::new(crate::ParagraphBreakEngine),
        Box::new(crate::TypingEngine::default()),
        Box::new(crate::CaretEngine::default()),
        Box::new(crate::TextInputInfoEngine),
    );
    with_command_page(editor,None,"<!doctype html><body style='margin:0'><div id='edit' contenteditable='true' style='width:260px;height:64px;font:20px/32px monospace'>ab</div></body>",|page|{
        page.SetSystemCursorSize(0.,0.).unwrap();
        eval(page,"window.field=document.getElementById('edit');field.focus();getSelection().collapse(field.firstChild,0)");
        test(page,&trace);
    });
}
fn check(trace: &Trace, moving: bool, kind: &str) {
    let prepared = trace.prepared.take();
    assert_eq!(prepared.len(), 1);
    assert_eq!(
        trace.inserted.take(),
        [(prepared[0], moving, kind.to_owned())]
    );
}

#[test]
fn the_installed_parent_can_skip_preparation_and_handle_the_next_edit() {
    crate::test_thread::run(|| {
        with_replacement(|page, trace| {
            trace.skip.set(true);
            eval(page, "window.inputs = 0;
                field.addEventListener('input', () => inputs++);
                if(document.execCommand('insertHTML',false,'<b>first</b>')) throw Error('expected abort');
                if(inputs || field.innerHTML !== 'ab' || document.queryCommandEnabled('undo')) throw Error(field.innerHTML)");
            assert_eq!(trace.replacements.get(), 1);
            assert!(trace.prepared.borrow().is_empty());
            assert!(trace.inserted.borrow().is_empty());

            trace.skip.set(false);
            eval(page, "document.execCommand('insertHTML',false,'<b>second</b>');
                if(!field.querySelector('b') || !document.execCommand('undo') || field.innerHTML !== 'ab') throw Error(field.innerHTML)");
            assert_eq!(trace.replacements.get(), 2);
            check(trace, false, "kNone");
        });
    });
}

#[test]
fn dom_and_drop_reuse_the_prepared_fragment_and_keep_distinct_input_types() {
    crate::test_thread::run(|| {
        with_replacement(|page, trace| {
            eval(page,"document.execCommand('insertHTML',false,'<b>rich</b>');
            if(!field.querySelector('b') || !document.execCommand('undo') || field.innerHTML!=='ab') throw Error(field.innerHTML)");
            check(trace, false, "kNone");
            assert!(trace.whitespace.take().is_empty());
            drop_at_end(page, true);
            check(trace, false, "kInsertFromDrop");
            assert_eq!(trace.whitespace.take(), ["space", "normalize"]);
            eval(
                page,
                "if(field.textContent!=='ab rich') throw Error(field.innerHTML)",
            );
            eval(page,"if(!field.querySelector('b') || !document.execCommand('undo') || field.innerHTML!=='ab') throw Error(field.innerHTML)");
        })
    });
}

#[test]
fn moving_a_list_paragraph_preserves_the_outer_undo_transaction() {
    crate::test_thread::run(|| {
        with_replacement(|page, trace| {
            eval(page,"field.innerHTML='<ul><li>hello</li></ul><p>world</p>';
            getSelection().collapse(field.firstChild.firstChild.firstChild,1);
            window.before=field.innerHTML;window.seen=[];
            field.addEventListener('input',e=>seen.push(e.inputType));
            document.execCommand('outdent');
            if(field.querySelector('li')||seen.join(',')!=='formatOutdent')throw Error(field.innerHTML+' '+seen)");
            check(trace, true, "kNone");
            assert!(trace.whitespace.take().is_empty());
            eval(page,"if(!document.execCommand('undo')||field.innerHTML!==before)throw Error(field.innerHTML)");
        })
    });
}

#[test]
fn drop_can_preserve_boundaries_without_skipping_normalization_or_undo() {
    crate::test_thread::run(|| {
        with_replacement(|page, trace| {
            trace.preserve.set(true);
            drop_at_end(page, true);
            assert_eq!(trace.whitespace.take(), ["space", "normalize"]);
            eval(page,"if(field.textContent!=='abrich') throw Error(field.innerHTML);
                if(!document.execCommand('undo') || field.innerHTML!=='ab') throw Error(field.innerHTML)");
        })
    });
}

#[test]
fn plain_paste_normalizes_only_the_inserted_text() {
    use interaction::events::{EventRef, TextEvent};
    crate::test_thread::run(|| {
        with_replacement(|page, trace| {
            eval(page, "getSelection().collapse(field.firstChild,1)");
            let node = super::id(&page.state, "edit");
            let frame = page.state.RootInteraction().unwrap();
            let document = page.MainDocument().engines.document.Handle();
            let clock = frame.Query().EventClock();
            let data = [120, 160, 121];
            let event = TextEvent::CreateForPlainTextPaste(None, &data, false, clock.as_ref());
            frame.DispatchNativeDOMEvent(EventRef::new(event), node, &document);
            check(trace, false, "kInsertFromPaste");
            assert_eq!(trace.whitespace.take(), ["normalize"]);
            eval(page, "if(field.textContent!=='ax yb')throw Error(field.innerHTML);
                if(!document.execCommand('undo')||field.innerHTML!=='ab') throw Error(field.innerHTML)");
        })
    });
}

#[test]
fn replacing_a_backward_range_and_undo_use_the_same_utf16_boundaries() {
    crate::test_thread::run(|| {
        with_replacement(|page, _| {
            eval(
                page,
                "window.sel = window.getSelection();
                field.firstChild.replaceData(0, 2, 'a😀bc');
                sel.setBaseAndExtent(field.firstChild, 4, field.firstChild, 1);
                if (sel.toString() !== '😀b') throw Error('range ' + sel.toString());
                document.execCommand('insertHTML', false, '<b>x</b>');
                if (field.textContent !== 'axc') throw Error(field.innerHTML);
                if (!document.execCommand('undo') || field.textContent !== 'a😀bc')
                    throw Error('undo ' + field.innerHTML);",
            );
        });
    });
}
