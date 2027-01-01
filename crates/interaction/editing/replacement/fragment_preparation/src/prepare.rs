//! Chromium replace_selection_command.cc:193-454.
use interaction_editing_core::core::editing::{
    commands::{
        editing_document::EditingDocument,
        paragraph_editing_context::{EditResult, EditingAborted},
        selection_replacement::{FragmentPreparationContext, ReplacementFragment},
    },
    position::PositionTree,
    text_offset_mapping::NextNode,
};

fn AppendChild(document: &EditingDocument, node: u64, parent: u64) -> EditResult {
    document
        .AppendChild(&parent, &node)
        .then_some(())
        .ok_or(EditingAborted)
}
/// replace_selection_command.cc:193-312. Native fragment identities remain
/// in the destination Document throughout test rendering and reconstruction.
pub(super) fn Prepare(
    fragment: &mut ReplacementFragment,
    c: &FragmentPreparationContext<'_, '_, '_>,
    root: u64,
) -> EditResult {
    if fragment.FirstChild(c.GetDocument()).is_none() {
        return Ok(());
    }
    c.GetDocument().UpdateStyleAndLayout();
    let control = c.GetDocument().EnclosingTextControl(root);
    let rich = c.IsRichlyEditable(root);
    if !c.HasBeforeTextInsertedListener(root) && control.is_none() && rich {
        return StripInterchangeNodes(fragment.root, fragment, c.GetDocument());
    }
    if !rich {
        let plain = (0..c.GetDocument().ChildCount(&fragment.root))
            .filter_map(|i| c.GetDocument().ChildAt(&fragment.root, i))
            .all(|n| {
                c.GetDocument().IsText(&n)
                    || Some(n) == fragment.LastChild(c.GetDocument())
                        && c.GetDocument().IsInterchangeNewline(n)
            });
        if plain {
            StripInterchangeNodes(fragment.root, fragment, c.GetDocument())?;
            let original = c.GetDocument().FragmentTextContent(fragment.root);
            let text = c.BeforeTextInserted(root, &original)?;
            if original.as_ref() != text.as_ref() {
                fragment.root = c.CreateFragmentFromText(&text)?;
                StripInterchangeNodes(fragment.root, fragment, c.GetDocument())?;
            }
            UpdateTrivialReplacementText(fragment, c);
            if control.is_some_and(|(_, textarea)| textarea) {
                UpdateFragmentForTextArea(fragment, c)?;
            }
            return Ok(());
        }
    }
    UpdateTrivialReplacementText(fragment, c);
    let holder = InsertFragmentForTestRendering(fragment, c, root)?;
    let text_result = c.TestRenderingText(holder);
    // Always restore the original native nodes if lifecycle/text extraction
    // aborts; a failed query must not leave the holder in the editable root.
    let text = match text_result {
        Ok(text) => text,
        Err(error) => {
            RestoreAndRemoveTestRenderingNodesToFragment(fragment, c, holder)?;
            return Err(error);
        }
    };
    let prepared = StripInterchangeNodes(holder, fragment, c.GetDocument())
        .and_then(|_| RemoveUnrenderedNodes(c, holder));
    RestoreAndRemoveTestRenderingNodesToFragment(fragment, c, holder)?;
    prepared?;
    let inserted = c.BeforeTextInserted(root, &text)?;
    if text.as_slice() != inserted.as_ref() || !c.IsRichlyEditable(root) {
        c.GetDocument().UpdateStyleAndLayout();
        fragment.root = c.CreateFragmentFromText(&inserted)?;
        UpdateTrivialReplacementText(fragment, c);
        if fragment.FirstChild(c.GetDocument()).is_none() {
            return Ok(());
        }
        let holder = InsertFragmentForTestRendering(fragment, c, root)?;
        let prepared = StripInterchangeNodes(holder, fragment, c.GetDocument())
            .and_then(|_| RemoveUnrenderedNodes(c, holder));
        RestoreAndRemoveTestRenderingNodesToFragment(fragment, c, holder)?;
        prepared?;
    }
    Ok(())
}
fn UpdateTrivialReplacementText(
    fragment: &mut ReplacementFragment,
    c: &FragmentPreparationContext<'_, '_, '_>,
) {
    fragment.trivial_text = fragment
        .FirstChild(c.GetDocument())
        .filter(|&first| Some(first) == fragment.LastChild(c.GetDocument()))
        .and_then(|first| c.GetDocument().TextNodeData(first));
}
/// Source :314-353. Only LF-bearing text nodes are recreated; all other
/// nodes are moved, retaining their native identity and attributes.
fn UpdateFragmentForTextArea(
    fragment: &mut ReplacementFragment,
    c: &FragmentPreparationContext<'_, '_, '_>,
) -> EditResult {
    let mut replacement = None;
    let mut node = fragment.FirstChild(c.GetDocument());
    while let Some(current) = node {
        node = c.GetDocument().NextSibling(&current);
        let Some(text) = c
            .GetDocument()
            .TextNodeData(current)
            .filter(|s| s.contains(&10))
        else {
            if let Some(destination) = replacement {
                AppendChild(c.GetDocument(), current, destination)?;
            }
            continue;
        };
        let destination = match replacement {
            Some(fragment) => fragment,
            None => {
                let destination = c.GetDocument().CreateDocumentFragment()?;
                while let Some(first) = fragment
                    .FirstChild(c.GetDocument())
                    .filter(|n| *n != current)
                {
                    AppendChild(c.GetDocument(), first, destination)?;
                }
                replacement = Some(destination);
                destination
            }
        };
        c.GetDocument().AppendTextOrBr(&text, destination)?;
    }
    if let Some(destination) = replacement {
        fragment.root = destination;
    }
    Ok(())
}
/// Source :386-425. These are DOM operations, deliberately outside undo.
fn InsertFragmentForTestRendering(
    fragment: &ReplacementFragment,
    c: &FragmentPreparationContext<'_, '_, '_>,
    root: u64,
) -> EditResult<u64> {
    let holder = c.GetDocument().CreateElement("div");
    if !c.GetDocument().Exists(holder) {
        return Err(EditingAborted);
    }
    while let Some(node) = fragment.FirstChild(c.GetDocument()) {
        AppendChild(c.GetDocument(), node, holder)?;
    }
    AppendChild(c.GetDocument(), holder, root)?;
    c.GetDocument().UpdateStyleAndLayout();
    Ok(holder)
}
fn RestoreAndRemoveTestRenderingNodesToFragment(
    fragment: &ReplacementFragment,
    c: &FragmentPreparationContext<'_, '_, '_>,
    holder: u64,
) -> EditResult {
    while let Some(node) = c.GetDocument().ChildAt(&holder, 0) {
        AppendChild(c.GetDocument(), node, fragment.root)?;
    }
    c.GetDocument().RemoveFragmentNode(holder)
}
fn RemoveUnrenderedNodes(c: &FragmentPreparationContext<'_, '_, '_>, holder: u64) -> EditResult {
    let mut unrendered = Vec::new();
    let mut node = c.GetDocument().ChildAt(&holder, 0);
    while let Some(current) = node {
        if !c.IsNodeRendered(current) && !c.IsTableStructure(current) {
            unrendered.push(current);
        }
        node = NextNode(c.GetDocument(), &current, Some(&holder));
    }
    for node in unrendered {
        c.GetDocument().RemoveFragmentNode(node)?;
    }
    Ok(())
}
/// replace_selection_command.cc:426-454. Nodes remain in their native
/// destination Document; only the two source interchange flags persist.
fn StripInterchangeNodes(
    root: u64,
    fragment: &mut ReplacementFragment,
    c: &EditingDocument,
) -> EditResult {
    fragment.interchange_start = false;
    fragment.interchange_end = false;
    let mut node = c.ChildAt(&root, 0);
    while let Some(n) = node {
        if c.IsInterchangeNewline(n) {
            fragment.interchange_start = true;
            c.RemoveFragmentNode(n)?;
            break;
        }
        node = c.ChildAt(&n, 0);
    }
    if c.ChildCount(&root) == 0 {
        return Ok(());
    }
    let mut node = c
        .ChildCount(&root)
        .checked_sub(1)
        .and_then(|i| c.ChildAt(&root, i));
    while let Some(n) = node {
        if c.IsInterchangeNewline(n) {
            fragment.interchange_end = true;
            c.RemoveFragmentNode(n)?;
            break;
        }
        node = c
            .ChildCount(&n)
            .checked_sub(1)
            .and_then(|i| c.ChildAt(&n, i));
    }
    Ok(())
}
