/*
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 *           (C) 1999 Antti Koivisto (koivisto@kde.org)
 *           (C) 2001 Dirk Mueller (mueller@kde.org)
 * Copyright (C) 2004, 2005, 2006, 2007, 2010 Apple Inc. All rights reserved.
 *           (C) 2006 Alexey Proskuryakov (ap@nypop.com)
 *
 * This library is free software; you can redistribute it and/or
 * modify it under the terms of the GNU Library General Public
 * License as published by the Free Software Foundation; either
 * version 2 of the License, or (at your option) any later version.
 *
 * This library is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 * Library General Public License for more details.
 *
 * You should have received a copy of the GNU Library General Public License
 * along with this library; see the file COPYING.LIB.  If not, write to
 * the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 * Boston, MA 02110-1301, USA.
 *
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/html_label_element.h:43-47,66-79,83
// Source: third_party/blink/renderer/core/html/forms/html_label_element.cc:55-111,127-293

use super::{DefaultEvent, DefaultEventHandler, ReadNode};
use crate::{
    activation::{ILabelActivationFrame, LabelActivationInput},
    core::{
        dom::{
            element::SelectionBehaviorOnFocus,
            focus_params::{FocusParams, FocusTrigger},
        },
        html::focus_options::FocusOptions,
    },
    public::mojom::input::focus_type::FocusType,
};
use std::rc::Rc;

impl DefaultEventHandler<'_> {
    pub(super) fn HandleLabelClick(&self, label: u64, event: &DefaultEvent<'_>) -> bool {
        let Some(engine) = self.context.host.ActivationEngine() else {
            return false;
        };
        engine.HandleLabelClick(&LabelActivationInput {
            label,
            trusted: event.Trusted(),
            state: &self.context.default_action_state.labels,
            frame: &LabelFrame {
                handler: self,
                label,
                event: *event,
            },
        })
    }
}

struct LabelFrame<'a, 'b> {
    handler: &'a DefaultEventHandler<'b>,
    label: u64,
    event: DefaultEvent<'a>,
}

impl ILabelActivationFrame for LabelFrame<'_, '_> {
    fn Control(&self) -> Option<u64> {
        ReadNode(&self.handler.context.document, self.label, |d, _, i| {
            d.LabelControl(i).map(|control| d.Node(control).Id())
        })
        .flatten()
    }

    fn RawTarget(&self) -> Option<u64> {
        self.event.RawTargetNodeId()
    }

    fn ControlContains(&self, control: u64, target: u64) -> bool {
        ReadNode(&self.handler.context.document, target, |d, _, index| {
            d.FindNodeById(control)
                .is_some_and(|control| d.IsShadowIncludingInclusiveAncestor(control, index))
        })
        .unwrap_or(false)
    }

    // HTMLLabelElement::IsInInteractiveContent (html_label_element.cc:169-184).
    // Read the original node contexts, even if a listener moved the target.
    fn HasInteractiveContentInPath(&self) -> bool {
        let event = self.event.Native().borrow();
        let base = event.BaseEvent();
        if !base.HasEventPath() {
            return false;
        }
        let path = base.GetEventPath();
        let owner = self.handler.context.document.borrow();
        let d = owner.GetDocument();
        for context in path.borrow().NodeEventContexts() {
            let Some(index) = context.GetNode().Index(d) else {
                continue;
            };
            let node = d.Node(index);
            if node.Id() == self.label {
                break;
            }
            if node.IsHTMLElement("button")
                || node.IsHTMLElement("label")
                || d.IsNativeHTMLInteractiveContent(index)
            {
                return true;
            }
        }
        false
    }

    fn UpdateStyleAndLayout(&self) {
        if let Some(frame) = &self.handler.context.frame_host {
            let _ = frame
                .UpdateLifecycle(interaction_hit_testing::frame::LifecycleTarget::StyleAndLayout);
        }
    }

    fn PositionedClickCount(&self) -> Option<i32> {
        let owner = self.event.Native().borrow();
        let mouse = owner.AsMouseEvent()?;
        mouse.HasPosition().then(|| mouse.ClickCount())
    }

    fn LabelIsSelectable(&self) -> bool {
        self.handler
            .context
            .frame_host
            .as_ref()
            .is_some_and(|frame| {
                frame
                    .ReadView(|view| {
                        view.LayoutOutput()?
                            .Node(self.label)
                            .map(|node| node.EditingIsSelectable())
                    })
                    .ok()
                    .flatten()
                    .unwrap_or(false)
            })
    }

    fn SelectionIsRange(&self) -> bool {
        self.handler.context.host.DocumentSelectionIsRange()
    }

    fn MouseDownWasSingleClickInSelection(&self) -> bool {
        self.handler
            .context
            .selection_controller_state
            .MouseDownWasSingleClickInSelection()
    }

    fn TargetCanStartSelection(&self, target: u64) -> bool {
        self.handler.context.host.CanStartSelection(target)
    }

    fn ControlIsMouseFocusableOrDelegatesFocus(&self, control: u64) -> bool {
        self.handler
            .context
            .host
            .IsMouseFocusableOrDelegatesFocus(control)
    }

    fn FocusControl(&self, control: u64, trusted: bool) {
        // html_label_element.cc:260-270. Script clicks are not user gestures.
        let focus_type = if trusted {
            FocusType::kMouse
        } else {
            FocusType::kScript
        };
        let params = FocusParams::new(
            SelectionBehaviorOnFocus::kRestore,
            focus_type,
            None,
            Rc::new(FocusOptions::default()),
            FocusTrigger::kScript,
        );
        self.handler.context.host.FocusWithParams(control, &params);
    }

    fn DispatchSimulatedClick(&self, control: u64) {
        self.handler
            .context
            .host
            .DispatchSimulatedClick(control, self.event.Native());
    }
}
