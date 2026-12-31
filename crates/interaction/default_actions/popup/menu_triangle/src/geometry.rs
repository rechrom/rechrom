// Copyright 2026 The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: menu_safe_triangle.h:38-137; .cc:25-391.
use crate::{Finish, MenuTriangleInput, PointerDomError};
use dom_values::popup_types::MenuTriangleId;
use gfx::{PointF, QuadF};
// Source: .cc:43-167. The center/padding and closest finite edge calculation
// preserve gfx::Vector2dF's single precision rather than using a new polygon.
pub(super) fn MaybeCreate(
    e: &MenuTriangleInput<'_>,
    invoker: u64,
    submenu: u64,
) -> Result<(), PointerDomError> {
    if !e.OwningMenuIsList(invoker) {
        return Ok(());
    }
    let Some(mouse) = e.LastMousePosition() else {
        return Ok(());
    };
    e.frame.UpdateStyleAndLayoutTreeForElement(submenu);
    let Some(item_quads) = e.AbsoluteQuads(invoker)? else {
        return Ok(());
    };
    let Some(submenu_quads) = e.AbsoluteQuads(submenu)? else {
        return Ok(());
    };
    if !item_quads.iter().any(|quad| quad.Contains(mouse)) || submenu_quads.len() != 1 {
        return Ok(());
    }
    let submenu_quad = submenu_quads[0];
    let edges = [
        (*submenu_quad.p1(), *submenu_quad.p2()),
        (*submenu_quad.p2(), *submenu_quad.p3()),
        (*submenu_quad.p3(), *submenu_quad.p4()),
        (*submenu_quad.p4(), *submenu_quad.p1()),
    ];
    let distance = |(p1, p2): (PointF, PointF)| {
        let a = (p1.x() - mouse.x(), p1.y() - mouse.y());
        let b = (p2.x() - mouse.x(), p2.y() - mouse.y());
        let mut direction = (p2.x() - p1.x(), p2.y() - p1.y());
        let length = (direction.0 * direction.0 + direction.1 * direction.1).sqrt();
        if length != 0.0 {
            direction.0 /= length;
            direction.1 /= length;
        }
        let dot_a = a.0 * direction.0 + a.1 * direction.1;
        let dot_b = b.0 * direction.0 + b.1 * direction.1;
        if dot_a.is_sign_negative() == dot_b.is_sign_negative() {
            (a.0 * a.0 + a.1 * a.1)
                .sqrt()
                .min((b.0 * b.0 + b.1 * b.1).sqrt())
        } else {
            let perpendicular = (a.0 - direction.0 * dot_a, a.1 - direction.1 * dot_a);
            (perpendicular.0 * perpendicular.0 + perpendicular.1 * perpendicular.1).sqrt()
        }
    };
    let mut closest = 0;
    let mut minimum = distance(edges[0]);
    for (index, edge) in edges.iter().enumerate().skip(1) {
        let value = distance(*edge);
        if value < minimum {
            minimum = value;
            closest = index;
        }
    }
    let mut triangle = QuadF::new(mouse, mouse, edges[closest].0, edges[closest].1);
    let center = triangle.CenterPoint();
    let pad = |p: PointF| {
        let mut offset = (p.x() - center.x(), p.y() - center.y());
        let length = (offset.0 * offset.0 + offset.1 * offset.1).sqrt();
        if length != 0.0 {
            let scale = 10.0 / length;
            offset.0 *= scale;
            offset.1 *= scale;
        }
        PointF::new(p.x() + offset.0, p.y() + offset.1)
    };
    triangle.set_p1(pad(*triangle.p1()));
    triangle.set_p2(pad(*triangle.p2()));
    triangle.set_p3(pad(*triangle.p3()));
    triangle.set_p4(pad(*triangle.p4()));
    let owner = e.Create(invoker, submenu, triangle, submenu_quad)?;
    e.SetMenuSafeTriangle(owner);
    Ok(())
}

// Source .cc:169-227.
pub(super) fn Recheck(
    e: &MenuTriangleInput<'_>,
    id: MenuTriangleId,
) -> Result<(), PointerDomError> {
    assert_eq!(e.GetMenuSafeTriangle(), Some(id));
    let facts = e
        .Facts(id)
        .expect("active menu triangle retains its original nodes");
    if !e.host.IsTopmostMenu(facts.submenu) {
        return Finish(e, id, false);
    }
    if let Some(mouse) = e.LastMousePosition() {
        if facts.triangle.Contains(mouse) || facts.submenu_quad.Contains(mouse) {
            return Ok(());
        }
    }
    Finish(e, id, false)
}

impl MenuTriangleInput<'_> {
    fn OwningMenuIsList(&self, invoker: u64) -> bool {
        self.frame.Write(|d| {
            if let Some(node) = d.FindNodeById(invoker) {
                d.EnsureMenuItemAncestorCache(node);
            }
        });
        self.frame.Read(|d| {
            d.PopupLifecycleState()
                .menu_item_owners
                .get(&invoker)
                .copied()
                .flatten()
                .and_then(|owner| d.FindNodeById(owner))
                .is_some_and(|node| d.Node(node).IsHTMLElement("menulist"))
        })
    }
    fn LastMousePosition(&self) -> Option<gfx::PointF> {
        // MouseEventManager's last known position (EventHandling, C8b),
        // None while it is unknown.
        self.frame.host.LastKnownMousePositionInViewport()
    }
    fn AbsoluteQuads(&self, node: u64) -> Result<Option<Vec<gfx::QuadF>>, PointerDomError> {
        // Element::AbsoluteQuads after UpdateStyleAndLayoutForNode; none
        // without a LayoutObject.
        self.frame.ReadLayoutForNode(node, |view| {
            let output = view
                .LayoutOutput()
                .ok_or(PointerDomError::MissingDialogGeometry(node))?;
            Ok(output.Node(node).map(|node| node.AbsoluteQuads()))
        })
    }
}
