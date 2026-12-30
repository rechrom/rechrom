//! Handoffs to the DOM area's geometry wrappers
//! (`webapi_dom::geometry_wrappers`) over the Window store and the Page's
//! geometry door.
use super::*;
use webapi_dom::geometry_wrappers as geometry;

impl DOMJavaScriptBindings {
    pub(super) fn GeometryImplements(&self, receiver: HostObjectId, interface: &str) -> bool {
        geometry::GeometryImplements(&*self.native_store, receiver, interface)
    }

    pub(super) fn IsGeometryList(&self, receiver: HostObjectId) -> bool {
        geometry::IsGeometryList(&*self.native_store, receiver)
    }

    pub(super) fn DispatchGeneratedGeometry(
        &self,
        receiver: HostObjectId,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        geometry::DispatchGeneratedGeometry(&*self.native_store, receiver, operation, member, arguments)
    }

    pub(super) fn ConstructGeometry(
        &self,
        interface: &str,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        if webapi_dom::geometry::IsExtendedGeometryInterface(interface)
            && !crate::modules::DOMGeometry::installed(&self.services.host.web_api)
        {
            return None;
        }
        geometry::ConstructGeometry(&*self.native_store, interface, operation, member, arguments)
    }

    pub(super) fn ElementGeometryCall(&mut self, receiver: HostObjectId, member: &str) -> Option<HostResult> {
        geometry::ElementGeometryCall(&*self.native_store, &self.document, self.services.host.read_geometry.as_mut(), receiver, member)
    }

    /// CaretPosition.getClientRect (a host member of the generated
    /// CaretPosition): `None` when `receiver` is not a CaretPosition.
    pub(super) fn CaretPositionClientRect(&mut self, receiver: HostObjectId) -> Option<HostResult> {
        let position = webapi_dom::wrappers::NativeOf::<webapi_dom::caret_position::CaretPositionOwner>(
            &*self.native_store,
            receiver,
        )
        .ok()?;
        Some(geometry::CollapsedRangeBoundingRect(
            &*self.native_store,
            &self.document,
            self.services.host.read_range_geometry.as_mut(),
            position.node_id,
            position.offset,
        ))
    }
    /// Range.getClientRects / getBoundingClientRect (host members of the
    /// generated Range): `None` when `receiver` is not a live Range.
    pub(super) fn RangeGeometryCall(&mut self, receiver: HostObjectId, member: &str) -> Option<HostResult> {
        let range = self.DOMArea().NativeRange(receiver)?.0.clone();
        geometry::RangeGeometryCall(
            &*self.native_store,
            &self.document,
            self.services.host.read_range_geometry.as_mut(),
            &range,
            member,
        )
    }
}
