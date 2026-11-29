// Copyright (C) 2005, 2006 Apple Computer, Inc. All rights reserved.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/editing/commands/insert_paragraph_separator_command.cc:92-697.
//! The editing commands' abort result: a command stops when its live DOM or
//! layout owner changed under it (CompositeEditCommand's EditingState abort).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditingAborted;
pub type EditResult<T = ()> = Result<T, EditingAborted>;
