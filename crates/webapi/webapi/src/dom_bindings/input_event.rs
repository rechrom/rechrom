//! InputEvent services of the realm. The InputEvent constructor, attributes,
//! target ranges and initUIEvent live in the events area
//! (`webapi_events::input_event`, reached through this realm's
//! `ScriptEventHost`, see script_event.rs); DataTransfer.setDragImage stays
//! with the DataTransfer bindings here.
//! Chromium core/events/input_event.cc:121-142;
//! core/clipboard/data_transfer.cc:408-426.
use super::*;

impl DOMJavaScriptBindings {
    pub(super) fn CallInputEventService(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        if member == "__inputDataTransferSetDragImage" {
            return Some(self.SetInputDataTransferDragImage(receiver, arguments));
        }
        webapi_events::input_event::CallInputEventService(self, receiver, member, arguments)
    }

    fn SetInputDataTransferDragImage(
        &mut self,
        receiver: HostObjectId,
        arguments: &[HostValue],
    ) -> HostResult {
        let Some(transfer) = self
            .native_store
            .InputDataTransferFromValue(&HostValue::Object(HostObjectRef { id: receiver }))
        else {
            return Self::type_error("Illegal DataTransfer invocation");
        };
        let [HostValue::Object(image), HostValue::Number(x), HostValue::Number(y)] = arguments
        else {
            return Self::type_error("DataTransfer drag image requires an Element and coordinates");
        };
        let (is_element, detached_image) = {
            let document = self.document.borrow();
            let document = document.GetDocument();
            match document.FindNodeById(image.id) {
                Some(i) if document.Node(i).Type() == DOMNodeType::kElement => (
                    true,
                    (document.Node(i).IsHTMLElement("img") && !document.IsConnectedToDocument(i))
                        .then(|| {
                            document
                                .ExistingHTMLImageLoader(i)
                                .and_then(|loader| loader.GetContent())
                        }),
                ),
                _ => (false, None),
            }
        };
        if !is_element {
            return Self::type_error("DataTransfer drag image requires an Element");
        }
        // data_transfer.cc:408-426. Copy/paste DataTransfer ignores drag images.
        // HTMLImageElement::CachedImage reads its resident ImageLoader rather
        // than a LayoutImage, which a detached image does not have.
        if transfer.IsForDragAndDrop() && transfer.CanWriteData() {
            let Some(zoom) = self
                .services
                .host
                .read_layout_zoom
                .as_ref()
                .map(|read| read())
            else {
                return HostResult::Failure(
                    JavaScriptExceptionKind::kRuntimeError,
                    "DataTransfer image Frame zoom is unavailable",
                );
            };
            let location = foundation::gfx::ScaleToRoundedPointUniform(
                foundation::gfx::Point::new(*x as i32, *y as i32),
                zoom,
            );
            let location = (location.x(), location.y());
            if let Some(content) = detached_image {
                let resource = match content {
                    Some(content) => {
                        let Some(retain) = self.services.host.retain_drag_image.as_ref() else {
                            return HostResult::Failure(
                                JavaScriptExceptionKind::kRuntimeError,
                                "DataTransfer image resource producer is unavailable",
                            );
                        };
                        Some(retain(content))
                    }
                    None => None,
                };
                if let Some(resource) = resource {
                    transfer.SetDragImageResource(resource, location);
                } else {
                    transfer.ClearDragImage();
                }
                self.host_graph.Publish([
                    javascript::javascript_runtime::HostObjectTraceChange::Reference {
                        owner: receiver,
                        slot: u64::MAX - 9,
                        target: None,
                    },
                ]);
                return HostResult::default();
            }
            let Some(target) = self
                .services
                .host
                .resolve_event_target
                .as_ref()
                .and_then(|resolve| resolve(image.id))
            else {
                return HostResult::Failure(
                    JavaScriptExceptionKind::kRuntimeError,
                    "DataTransfer drag image target is unavailable",
                );
            };
            transfer.SetDragImageElement(target, location);
            self.host_graph.Publish([
                javascript::javascript_runtime::HostObjectTraceChange::Reference {
                    owner: receiver,
                    slot: u64::MAX - 9,
                    target: Some(image.id),
                },
            ]);
        }
        HostResult::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dom::dom_mutation::ApplyDOMMutations;
    use javascript::{
        javascript_runtime::JavaScriptRuntime, quickjs_javascript_runtime::QuickJsJavaScriptRuntime,
    };

    #[test]
    fn input_event_target_ranges_snapshot_live_dom_boundaries() {
        let document = Rc::new(RefCell::new(html::html_parser::ParseHTML(
            "<p id=target>a😀b</p>",
        )));
        let changed = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document,
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    changed.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                );
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings);
        let bootstrap = runtime.Evaluate(&realm, crate::DOMBootstrapSource(), "browser:dom-webidl");
        assert!(bootstrap.Succeeded(), "{:?}", bootstrap.exception);
        let result = runtime.Evaluate(&realm, r#"
            function check(value, message) { if (!value) throw Error(message); }
            const text=document.getElementById('target').firstChild;
            const range=new StaticRange({startContainer:text,startOffset:1,endContainer:text,endOffset:3});
            const transfer=new DataTransfer();
            transfer.setData('text/plain','a\ud800b');
            const capabilities=new InputDeviceCapabilities({firesTouchEvents:true});
            const event=new InputEvent('beforeinput',{view:window,detail:4294967303,sourceCapabilities:capabilities,inputType:'deleteContentBackward',data:null,dataTransfer:transfer,targetRanges:[range]});
            check(event instanceof InputEvent,'native InputEvent prototype');
            check(event.view===window && event.detail===7,'native UIEvent initializer and long conversion');
            check(event.sourceCapabilities===capabilities && capabilities.firesTouchEvents,'native capabilities identity');
            check(event.dataTransfer===transfer && event.dataTransfer===event.dataTransfer,'canonical DataTransfer wrapper');
            check(event.dataTransfer.getData('text/plain')==='a\ud800b','DataTransfer exact UTF-16 owner');
            transfer.setData('text/plain','updated');
            check(event.dataTransfer.getData('text/plain')==='updated','InputEvent retains live DataTransfer owner');
            const defaults=new InputEvent('input');
            check(defaults.view===null && defaults.detail===0 && defaults.dataTransfer===null && defaults.sourceCapabilities===null,'nullable InputEvent defaults');
            const types=transfer.types;
            check(Object.isFrozen(types) && transfer.types===types,'cached frozen native types');
            const items=transfer.items;
            check(items instanceof DataTransferItemList && items.length===1,'native item list projection');
            check(items[0] instanceof DataTransferItem && items[0].kind==='string' && items[0].type==='text/plain','native indexed item projection');
            const item=items.add('other\ud800','application/x-example');
            check(item.kind==='string' && items.length===2 && transfer.types!==types,'native item mutation invalidates types');
            let duplicate=false;
            try { items.add('duplicate','application/x-example'); } catch(error) { duplicate=error.name==='NotSupportedError'; }
            check(duplicate,'native duplicate item exception');
            items.remove(1);
            check(items.length===1 && items[1]===undefined,'live indexed item removal');
            check(transfer.files instanceof FileList && transfer.files===transfer.files && transfer.files.length===0,'canonical FileList identity');
            check(transfer.files.item(0)===null && transfer.files[0]===undefined,'FileList bounds');
            transfer.setDragImage(document.body,2,3);
            check(event.data===null && event.inputType==='deleteContentBackward','native payload');
            const first=event.getTargetRanges();
            check(first.length===1 && first[0] instanceof StaticRange,'StaticRange projection');
            check(first[0].startContainer===text && first[0].endContainer===text,'canonical node wrappers');
            check(first[0].startOffset===1 && first[0].endOffset===3,'UTF-16 range offsets');
            text.textContent='replacement';
            const second=event.getTargetRanges();
            check(second[0].collapsed && second[0].startOffset===0,'canonical live Range mutation');
            check(first[0].startOffset===1 && first[0].endOffset===3,'static snapshot stays immutable');
            check(second[0]!==first[0] && second[0].startContainer===first[0].startContainer,'fresh ranges share stable nodes');
            UIEvent.prototype.initUIEvent.call(event,'input',true,true,null,-4);
            check(event.type==='input' && event.bubbles && event.cancelable && event.view===null && event.detail===-4,'initUIEvent mutates native owner');
            check(event.sourceCapabilities===null,'initUIEvent clears capabilities');
            UIEvent.prototype.initUIEvent.call(event,'beforeinput',false,false,window,9);
            check(event.view===window && event.detail===9,'initUIEvent retains the canonical Window binding');
            check(event.dataTransfer===transfer && event.inputType==='deleteContentBackward','UIEvent initialization preserves InputEvent payload');
            let threw=false;
            try { InputEvent.prototype.getTargetRanges.call({}); } catch (error) { threw=error instanceof TypeError; }
            check(threw,'InputEvent brand check');
            for (const options of [{view:{}},{dataTransfer:{}},{sourceCapabilities:{}}]) {
              threw=false;
              try { new InputEvent('input',options); } catch (error) { threw=error instanceof TypeError; }
              check(threw,'InputEvent nullable interface conversion');
            }
            let windowReads=0;
            const fakeWindow=new Proxy({}, {get(){++windowReads;return window;}});
            threw=false;
            try { new InputEvent('input',{view:fakeWindow}); } catch(error) { threw=error instanceof TypeError; }
            check(threw && windowReads===0,'Window brand conversion never invokes author properties');
        "#, "input-event-ranges.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
    }
}
