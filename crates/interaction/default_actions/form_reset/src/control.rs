/*
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 * Copyright (C) 2004-2012 Apple Inc. All rights reserved.
 * Copyright (C) 2010-2012 Google Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the source copyright and this
 * notice are retained. THIS SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: html_input_element.cc:1137-1147, html_text_area_element.cc:379-384.
// The textarea reset follows the Chromium translation in html_text_area_element.rs.
// Copyright (C) 1999 Lars Knoll and 2004-2008 Apple Inc. See Chromium COPYING.LIB.
use crate::FormResetInput;
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::input_value::DOMInputValueMode;
use dom::DOMFormControlClass as Control;
use std::rc::Rc;

impl FormResetInput<'_> {
    pub(super) fn Read<T>(
        &self,
        node: u64,
        read: impl FnOnce(&dom::Document, usize) -> T,
    ) -> Option<T> {
        let owner = self.document.borrow();
        let d = owner.GetDocument();
        Some(read(d, d.FindNodeById(node)?))
    }

    pub(super) fn ResetControl(&self, node: u64) {
        let Some(class) = self.Read(node, |d, i| d.FormControlClass(i)) else {
            return;
        };
        match class {
            Some(Control::Input) => self.ResetInput(node),
            Some(Control::TextArea) => {
                if let Some(value) = self.Read(node, |d, i| d.TextContentUTF16(i)) {
                    self.SetNonDirty(node, value);
                    self.Flag(node, DOMMutationType::kSetControlUserEdited, false);
                }
            }
            Some(Control::Select) => self.frame.ResetSelect(node),
            Some(Control::Output) => self.Flag(node, DOMMutationType::kResetOutput, false),
            Some(Control::Object) | None => {
                let mut owner = self.document.borrow_mut();
                let d = owner.GetDocumentMut();
                if let Some(i) = d
                    .FindNodeById(node)
                    .filter(|&i| d.IsFormAssociatedCustomElement(i))
                {
                    d.EnqueueElementInternalsFormReset(i);
                }
            }
            Some(Control::Fieldset | Control::Button) => {}
        }
    }

    fn ResetInput(&self, node: u64) {
        let Some(kind) = self.Read(node, |d, i| d.InputType(i)).flatten() else {
            return;
        };
        let value = match self.frame.InputValueMode(kind) {
            DOMInputValueMode::Value => Some(
                self.Read(node, |d, i| d.InputValueAttributeUTF16(i))
                    .flatten()
                    .unwrap_or_else(|| Rc::from([])),
            ),
            DOMInputValueMode::Filename => Some(Rc::from([])),
            DOMInputValueMode::Default | DOMInputValueMode::DefaultOn => None,
        };
        if let Some(value) = value {
            self.SetNonDirty(node, value);
            self.Flag(node, DOMMutationType::kSetControlNeedsValidityCheck, false);
        }
        // The value callback may have changed the default checked attribute.
        let checked = self
            .Read(node, |d, i| d.Node(i).FindAttribute("checked").is_some())
            .unwrap_or(false);
        self.Flag(node, DOMMutationType::kSetControlChecked, checked);
        self.Flag(node, DOMMutationType::kSetControlCheckednessDirty, false);
        self.Flag(node, DOMMutationType::kSetControlUserEdited, false);
    }

    fn Flag(&self, node: u64, mutation_type: DOMMutationType, value: bool) {
        (self.emit_mutation)(&DOMMutation {
            mutation_type,
            target_node_id: node,
            bool_value: value,
            ..Default::default()
        });
    }

    fn SetNonDirty(&self, node: u64, value: Rc<[u16]>) {
        let changed = self
            .Read(node, |d, i| {
                d.ControlValueUTF16(i).as_ref() != value.as_ref()
            })
            .unwrap_or(false);
        (self.emit_mutation)(&DOMMutation {
            mutation_type: DOMMutationType::kSetNonDirtyControlValue,
            target_node_id: node,
            utf16_value: Some(value),
            ..Default::default()
        });
        if changed {
            self.frame.DidResetControlValue(node);
        }
    }
}
