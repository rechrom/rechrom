// Copyright 2024 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
//
// Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// core/css/counters_attachment_context.cc:56-111,207-288,341-480,
// core/layout/page_container_layout_algorithm.cc:486-525.
use foundation::AtomicString;
use layout_base::internal::layout_view::LayoutView;
use layout_style::style::{computed_style::ComputedStyle, counter_directives::CounterDirectives};
use std::collections::HashMap;

// Only the document element, an accepted page and one margin can be
// active here. Page resets and all margin directives hide earlier values
// behind a scope boundary. Only page increments and sets cross a sheet.
#[derive(Default)]
pub(super) struct PageCounters {
    values: HashMap<AtomicString, i32>,
    total: Option<usize>,
    needs_total: bool,
}

impl PageCounters {
    // paginated_root_layout_algorithm.cc:42-49. The first pass inherits
    // the counters of the document element.
    pub fn FirstPass(view: &LayoutView) -> Self {
        let mut counters = Self::default();
        if let Some(root) = unsafe { view.DocumentElementBox().as_ref() } {
            if let Some(map) = unsafe { root.StyleRef().GetCounterDirectivesMap().as_ref() } {
                for (name, directive) in map.iter() {
                    if directive.IsDefined() {
                        counters
                            .values
                            .insert(name.clone(), directive.CombinedValue());
                    }
                }
            }
        }
        counters
    }

    // paginated_root_layout_algorithm.cc:126-131. This pass starts at
    // the first page, with a fresh context and a known total.
    pub fn CountPass(total: usize) -> Self {
        Self {
            total: Some(total),
            ..Self::default()
        }
    }

    pub fn NeedsTotalPageCount(&self) -> bool {
        self.needs_total
    }

    pub fn EnterPage(&mut self, page: Option<&ComputedStyle>) {
        let number = AtomicString::from_str("page");
        if let Some(map) =
            page.and_then(|style| unsafe { style.GetCounterDirectivesMap().as_ref() })
        {
            for (name, directive) in map.iter() {
                // A reset lives only on this page. Apply it at lookup so
                // leaving the page restores the previous value for free.
                if directive.IsDefined() && !directive.IsReset() {
                    let current = self.values.entry(name.clone()).or_default();
                    *current = CalculateCounterValue(*current, directive);
                }
            }
            if map.Contains(&number) {
                return;
            }
        }
        let current = self.values.entry(number).or_default();
        if let Some(next) = current.checked_add(1) {
            *current = next;
        }
    }

    pub fn GetCounterValues(
        &mut self,
        name: &AtomicString,
        page: &ComputedStyle,
        margin: &ComputedStyle,
    ) -> Vec<i32> {
        if name == "pages" {
            self.needs_total |= self.total.is_none();
            return vec![self.total.unwrap_or_default() as i32];
        }
        let page_directive = page.GetCounterDirectivesForIdentifier(name);
        let value = if page_directive.IsReset() {
            page_directive.CombinedValue()
        } else {
            self.values.get(name).copied().unwrap_or_default()
        };
        // The margin cannot leak a change into a sibling. Even counters()
        // stops at the first obscuring boundary in this context.
        let local = margin.GetCounterDirectivesForIdentifier(name);
        vec![CalculateCounterValue(value, &local)]
    }
}

fn CalculateCounterValue(current: i32, directive: &CounterDirectives) -> i32 {
    let argument = directive.CombinedValue();
    if directive.HasSet() || directive.IsReset() {
        argument
    } else {
        current.checked_add(argument).unwrap_or(current)
    }
}
