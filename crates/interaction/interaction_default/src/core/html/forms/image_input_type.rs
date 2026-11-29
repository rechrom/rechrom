//! Chromium image_input_type.cc:58-71. Only the activated submitter contributes
//! coordinates, including the nameless x/y branch.
//! image_input_type.cc:82-92 (ExtractClickLocation) and HandleDOMActivateEvent:
//! the activating click's offset is kept on the control's retained submission
//! state and the form is prepared for submission with the image as submitter.
use super::base_button_input_type::BaseButtonInputType;
use super::html_input_element::HTMLInputElement;
use super::input_type::{FormDataAppendAdmission, InputFormDataOperations, Type};
use crate::default_actions_unit::DefaultEvent;
use interaction_event_dispatch::core::fileapi::form_data::FormData;
use std::ops::Deref;
// Source: image_input_type.h:41 (ImageInputType : BaseButtonInputType).
pub struct ImageInputType<'a> {
    pub base: BaseButtonInputType<'a>,
}
impl<'a> ImageInputType<'a> {
    pub fn new(element: HTMLInputElement<'a>) -> Self {
        Self {
            base: BaseButtonInputType::new(Type::kImage, element),
        }
    }
    // ImageInputType::ExtractClickLocation, cc:82-92: the underlying
    // MouseEvent's offset, which the canonical MouseEvent already converts.
    fn ExtractClickLocation(event: &DefaultEvent<'_>) -> (i32, i32) {
        event
            .Native()
            .borrow()
            .BaseEvent()
            .UnderlyingEvent()
            .and_then(|underlying| {
                let underlying = underlying.borrow();
                let mouse = underlying.AsMouseEvent()?;
                mouse
                    .HasPosition()
                    .then(|| (mouse.offsetX() as i32, mouse.offsetY() as i32))
            })
            .unwrap_or_default()
    }
    // ImageInputType::HandleDOMActivateEvent.
    pub fn HandleDOMActivateEvent(&self, event: &DefaultEvent<'_>) {
        let element = self.base.GetElement();
        if element.IsDisabledFormControl() {
            return;
        }
        let Some(form) = element.Form() else {
            return;
        };
        let context = element.Context();
        if let Some(state) = context
            .default_action_state
            .FormControl(&context.document, element.NodeId())
        {
            state.image_point.set(Self::ExtractClickLocation(event));
        }
        // Event handlers can run.
        crate::default_actions_unit::input_types::SubmitForm(
            context,
            form,
            Some(element.NodeId()),
            true,
        );
        event.SetDefaultHandled();
    }
}
super::base_button_input_type::button_input_type_view!(ImageInputType);
impl<'a> Deref for ImageInputType<'a> {
    type Target = BaseButtonInputType<'a>;
    fn deref(&self) -> &Self::Target {
        &self.base
    }
}
impl ImageInputType<'_> {
    pub fn AppendWithOperations(
        activated: bool,
        element: &dyn InputFormDataOperations,
        data: &mut FormData,
    ) -> Result<(), FormDataAppendAdmission> {
        if !activated {
            return Ok(());
        }
        let (x, y) = element
            .ImageCoordinatesForFormData()
            .ok_or(FormDataAppendAdmission::ImageCoordinates)?;
        let name = element.NameForFormData();
        for (suffix, value) in [(b'x', x), (b'y', y)] {
            let mut key = name.to_vec();
            if !key.is_empty() {
                key.push(u16::from(b'.'));
            }
            key.push(u16::from(suffix));
            data.AppendFromElement(&key, &value.to_string().encode_utf16().collect::<Vec<_>>());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;
    struct Image;
    impl InputFormDataOperations for Image {
        fn NameForFormData(&self) -> Rc<[u16]> {
            Rc::from([])
        }
        fn ValueForFormData(&self) -> Rc<[u16]> {
            Rc::from([])
        }
        fn ImageCoordinatesForFormData(&self) -> Option<(i32, i32)> {
            Some((7, 11))
        }
    }
    #[test]
    fn only_activated_image_appends_coordinates_even_without_name() {
        let mut data = FormData::default();
        ImageInputType::AppendWithOperations(false, &Image, &mut data).unwrap();
        assert!(data.Entries().is_empty());
        ImageInputType::AppendWithOperations(true, &Image, &mut data).unwrap();
        assert_eq!(data.EncodeFormData(false), b"x=7&y=11");
    }
}
