//! History restoration requires the frame's live FocusController and
//! FrameSelection. Use the same attachment as a scriptless browser Page.
use super::Page;
use dom::form_controller::DocumentFormController as _;
use dom::{
    custom_elements::{
        CustomElementCallbacks, CustomElementDescriptor, CustomElementOptions,
        CustomElementReaction,
    },
    element_internals::ElementInternalsValue as V,
    persistent_document::{DOMAttribute, DOMNamespace},
};
use interaction::embedder::forms::PageFormController;
use interaction::mutation::InteractionDocument;
use std::rc::Rc;

fn document() -> (Page, InteractionDocument, Rc<PageFormController>, usize) {
    let page = Page::ForTesting(crate::CreatePageHostEnvironment(320, 200));
    let frame = page.state.MainFrame().CurrentDocument().unwrap();
    let controller = frame.form_controller.get().unwrap().clone();
    let document = frame.engines.document.Handle();
    let element = {
        let mut owner = document.borrow_mut();
        let d = owner.GetDocumentMut();
        let form = d.CreateElementDefault(DOMNamespace::kHTML, "form".into());
        let element = d.CreateElementDefault(DOMNamespace::kHTML, "x-history-field".into());
        d.SetAttribute(
            element,
            DOMAttribute {
                local_name: "name".into(),
                value: "field".into(),
                ..Default::default()
            },
        );
        d.AppendChild(d.Root(), form);
        d.AppendChild(form, element);
        element
    };
    (page, document, controller, element)
}

fn upgrade(document: &InteractionDocument, element: usize) {
    {
        let mut owner = document.borrow_mut();
        let d = owner.GetDocumentMut();
        let definition = d
            .RegisterCustomElementDefinitionWithOptions(
                CustomElementDescriptor {
                    name: "x-history-field".into(),
                    local_name: "x-history-field".into(),
                },
                Vec::new(),
                CustomElementCallbacks {
                    form_state_restore: true,
                    ..Default::default()
                },
                CustomElementOptions {
                    form_associated: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(matches!(
            d.PopCustomElementReaction(),
            Some(CustomElementReaction::Upgrade { .. })
        ));
        assert!(d.BeginCustomElementUpgrade(element, definition));
        d.AttachElementInternals(element).unwrap();
        d.SetElementInternalsFormValue(
            element,
            Some(V::String("constructor-value".into())),
            Some(V::String("constructor-state".into())),
        );
        d.CompleteCustomElementUpgrade(element, definition, true);
    }
    dom::attribute_lifecycle::DrainAttributeLifecycle(document);
}
#[test]
fn independent_document_history_owners_restore_custom_state_after_late_upgrade() {
    crate::test_thread::run(check_history_restoration);
}

fn check_history_restoration() {
    let mut histories = Vec::new();
    for role in ["root", "child"] {
        let (_page, document, controller, element) = document();
        upgrade(&document, element);
        let item = navigation_history::HistoryItemOwner::Create();
        item.SetDocumentStateOwner(controller.ControlStates());
        let mut owner = document.borrow_mut();
        let d = owner.GetDocumentMut();
        let mut state = fileapi::form_data::FormData::default();
        state.AppendString("role".into(), role.into());
        d.SetElementInternalsFormValue(
            element,
            Some(V::String(format!("{role}-edited-after-attachment"))),
            Some(V::FormData(Rc::new(state))),
        );
        drop(owner);
        // Freeze the existing HistoryItem payload exactly as host/session
        // history does; the new document never borrows the previous owner.
        histories.push((role, item.Snapshot()));
    }
    for (role, snapshot) in histories {
        let (_page, document, controller, element) = document();
        let item = navigation_history::HistoryItemOwner::Restore(&snapshot);
        controller.SetStateForNewControls(&item.DocumentState());
        controller.RestoreImmediately().unwrap();
        {
            let mut owner = document.borrow_mut();
            let d = owner.GetDocumentMut();
            for name in ["disabled", "readonly"] {
                d.SetAttribute(
                    element,
                    DOMAttribute {
                        local_name: name.into(),
                        ..Default::default()
                    },
                );
            }
        }
        upgrade(&document, element);
        let mut owner = document.borrow_mut();
        let d = owner.GetDocumentMut();
        let Some(CustomElementReaction::FormStateRestore {
            element: target,
            state: V::FormData(state),
            ..
        }) = d.PopCustomElementReaction()
        else {
            panic!("native custom state restore reaction");
        };
        assert_eq!(target, element);
        assert_eq!(state.Get("role").unwrap().StringForFormData(), role);
        assert!(d.PopCustomElementReaction().is_none());
        let values = d
            .SaveElementInternalsFormControlState(element)
            .iter()
            .map(|value| String::from_utf16_lossy(value))
            .collect::<Vec<_>>();
        assert_eq!(
            values,
            [
                "Value",
                "USVString",
                &format!("{role}-edited-after-attachment"),
                "State",
                "USVString",
                "constructor-state"
            ]
        );
    }
}
