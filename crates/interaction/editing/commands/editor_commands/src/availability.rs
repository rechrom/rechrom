//! EditorCommand::IsEnabled and CanExecute (editor_command.cc:1202-1379,
//! 2096-2198). Check source and permissions before entering a child.
use super::{
    table::{Action, Descriptor, Enable, Support},
    ClipboardCommand, ClipboardCommandContext, EditorCommandContext, EditorCommandEngine,
    EditorCommandSource as Source,
};
use interaction_editing_core::core::editing::commands::local_editor_commands::editor_command_queries::CommandQuery;

impl Descriptor {
    pub(super) fn IsSupported(&self, c: &CommandQuery<'_>, source: Source) -> bool {
        source == Source::kMenuOrKeyBinding
            || match self.support {
                Support::Dom => true,
                Support::Binding => false,
                Support::Paste => c.CanReadClipboard(source),
            }
    }
}

fn ClipboardAllowed(c: &CommandQuery<'_>, source: Source, command: ClipboardCommand) -> bool {
    use ClipboardCommand::*;
    match command {
        Copy | Cut => c.CanWriteClipboard(source),
        Paste | PasteAndMatchStyle | PasteGlobalSelection => c.CanReadClipboard(source),
    }
}

impl EditorCommandEngine {
    pub(super) fn Enabled(
        &self,
        ctx: &EditorCommandContext<'_>,
        d: &Descriptor,
    ) -> Result<bool, &'static str> {
        let c = CommandQuery(ctx.dispatch);
        let source = ctx.source;
        if !d.IsSupported(&c, source) {
            return Ok(false);
        }
        use Enable::*;
        let focus = || source == Source::kDom || c.SelectionHasFocus();
        Ok(match d.enable {
            Always => true,
            History => self.history.IsEnabled(&ctx.History()),
            Clipboard => {
                let Action::Clipboard(command) = d.action else {
                    return Err("Invalid clipboard command descriptor");
                };
                if !ClipboardAllowed(&c, source, command) {
                    return Ok(false);
                }
                return self.clipboard.IsEnabled(&ClipboardCommandContext::new(
                    ctx.dispatch,
                    command,
                    source,
                ));
            }
            _ if source == Source::kDom && c.HasActiveEditContext() => false,
            SelectAll => return c.SelectAllEnabled(source),
            // editor_command.cc:1236-1249. DOM delete also works at a caret.
            Delete => focus() && c.CanEdit() && (source == Source::kDom || c.IsRange()),
            EditableText | EditableTextOrCaretBrowsing => {
                source == Source::kMenuOrKeyBinding && c.HasActiveEditContext()
                    || focus() && c.CanEdit()
            }
            RichText => focus() && c.CanEditRichly(),
            RichRange | RemoveFormat => focus() && c.IsRange() && c.CanEditRichly(),
            VisibleSelection => focus() && (c.IsRange() || c.IsCaret() && c.CanEdit()),
            VisibleSelectionAndMark => {
                focus() && (c.IsRange() || c.IsCaret() && c.CanEdit()) && c.HasMark()
            }
            EditableCaret => focus() && c.IsCaret() && c.CanEdit(),
            Unselect => c.IsRange() || c.IsCaret() && c.CanEdit(),
        })
    }

    pub(super) fn CanExecute(
        &self,
        ctx: &EditorCommandContext<'_>,
        d: &Descriptor,
    ) -> Result<bool, &'static str> {
        if self.Enabled(ctx, d)? {
            return Ok(true);
        }
        // A disabled clipboard command can still dispatch a cancelable event.
        let Action::Clipboard(command) = d.action else {
            return Ok(false);
        };
        let c = CommandQuery(ctx.dispatch);
        Ok(d.IsSupported(&c, ctx.source) && ClipboardAllowed(&c, ctx.source, command))
    }
}
