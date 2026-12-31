/*
 * Copyright (C) 2011 Nokia Corporation and/or its subsidiary(-ies)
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
// Source: core/html/html_summary_element.cc:161-173,188-208,
// core/dom/element.cc:9184-9205.
#![allow(non_snake_case)]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SummaryActivationEvent {
    DOMActivate { raw_target: Option<u64> },
    Keyboard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SummaryAction {
    Ignore,
    ToggleOpen,
    Keyboard,
}

/// The initial Element::IsClickableControl checks use one DOM read.
pub enum SummaryTarget {
    NonElement,
    FormControlOrShadowContent,
    Element,
}

// Kept: live HTMLSummaryElement, ancestor and event operations from interaction_default.
pub trait ISummaryActivationFrame {
    fn IsMainSummary(&self) -> bool;
    fn ClassifyTarget(&self, node: u64) -> SummaryTarget;
    fn HasActivationBehavior(&self, node: u64) -> bool;
    fn ParentOrShadowHost(&self, node: u64) -> Option<u64>;
    fn ToggleOpen(&self);
    fn HandleKeyboardActivation(&self) -> bool;
}

pub struct SummaryActivationInput<'a> {
    pub summary: u64,
    pub event: SummaryActivationEvent,
    pub frame: &'a dyn ISummaryActivationFrame,
}

// Kept: HTMLSummaryElement::DefaultEventHandler policy, injected into activation.
pub trait ISummaryActivationEngine {
    fn Action(&self, input: &SummaryActivationInput<'_>) -> SummaryAction;
}

pub struct SummaryActivationEngine;

impl ISummaryActivationEngine for SummaryActivationEngine {
    fn Action(&self, input: &SummaryActivationInput<'_>) -> SummaryAction {
        if !input.frame.IsMainSummary() {
            return SummaryAction::Ignore;
        }
        match input.event {
            SummaryActivationEvent::Keyboard => SummaryAction::Keyboard,
            SummaryActivationEvent::DOMActivate { raw_target } => {
                if raw_target.is_some_and(|target| Self::IsClickableControl(input, target)) {
                    SummaryAction::Ignore
                } else {
                    SummaryAction::ToggleOpen
                }
            }
        }
    }
}

impl SummaryActivationEngine {
    // Element::IsClickableControl (element.cc:9184-9205). As in Blink,
    // inspect the raw target and stop before testing the summary itself.
    fn IsClickableControl(input: &SummaryActivationInput<'_>, mut node: u64) -> bool {
        let frame = input.frame;
        match frame.ClassifyTarget(node) {
            SummaryTarget::NonElement => return false,
            SummaryTarget::FormControlOrShadowContent => return true,
            SummaryTarget::Element => {}
        }
        while node != input.summary {
            if frame.HasActivationBehavior(node) {
                return true;
            }
            let Some(parent) = frame.ParentOrShadowHost(node) else {
                break;
            };
            node = parent;
        }
        false
    }
}
