//! NavigatorUA (core/frame/navigator_ua.{idl,cc}) and NavigatorUAData
//! (core/frame/navigator_ua_data.{idl,cc} at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15): `navigator.userAgentData`
//! over the embedder's blink::UserAgentMetadata, the generated
//! `NavigatorUADataImpl` of navigator_ua_data.idl.
//!
//! NavigatorUA::userAgentData (navigator_ua.cc:14-38) builds the object from
//! Platform::UserAgentMetadata on every read; the Window keeps one
//! NAVIGATOR_UA_DATA object over the same metadata instead (a Window-owned
//! platform object like Navigator's plugin arrays), so
//! `navigator.userAgentData === navigator.userAgentData` holds here where
//! Chromium returns a fresh wrapper. Its values never change for the
//! Window's lifetime, so every other observable is Chromium's.
//!
//! getHighEntropyValues ([CallWith=ScriptState]) runs in the facade's
//! script invocation (`window_global` prepares it with the runtime): its
//! promise is created there and resolved in a Window task, as Chromium
//! posts the resolution to the kPermission task runner
//! (navigator_ua_data.cc:174-179).

use javascript::javascript_runtime::{HostResult, HostValue, JavaScriptHostRuntime};
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult, IntoIDLValue};
use weborigin::user_agent_metadata::{UserAgentBrandList, UserAgentMetadata};

use crate::idl::{NavigatorUABrandVersion, UADataValues};
use crate::task_queue::WindowTaskQueue;

/// The Window's NavigatorUAData over the embedder's metadata. A member
/// call lends the realm runtime and the Window's task queue when it runs in
/// a script invocation (getHighEntropyValues creates and resolves its
/// promise through them).
pub struct NavigatorUAData<'a> {
    pub metadata: &'a UserAgentMetadata,
    pub runtime: Option<&'a mut dyn JavaScriptHostRuntime>,
    pub tasks: Option<&'a WindowTaskQueue>,
}

fn Text(value: &str) -> DOMString {
    DOMString::Text(value.to_owned())
}

/// NavigatorUAData::AddBrandVersion / AddBrandFullVersion
/// (navigator_ua_data.cc:27-57): one NavigatorUABrandVersion per entry.
fn BrandVersions(list: &UserAgentBrandList) -> Vec<NavigatorUABrandVersion> {
    list.iter()
        .map(|brand_version| NavigatorUABrandVersion {
            brand: Some(Text(&brand_version.brand)),
            version: Some(Text(&brand_version.version)),
        })
        .collect()
}

// cpp: third_party/blink/renderer/core/frame/navigator_ua_data.cc
impl crate::idl::NavigatorUADataImpl for NavigatorUAData<'_> {
    /// NavigatorUAData::brands (navigator_ua_data.cc:99-106).
    fn brands(&self) -> IDLResult<Vec<NavigatorUABrandVersion>> {
        Ok(BrandVersions(&self.metadata.brand_version_list))
    }
    /// NavigatorUAData::mobile (navigator_ua_data.cc:92-97).
    fn mobile(&self) -> IDLResult<bool> {
        Ok(self.metadata.mobile)
    }
    /// NavigatorUAData::platform (navigator_ua_data.cc:108-113).
    fn platform(&self) -> IDLResult<DOMString> {
        Ok(Text(&self.metadata.platform))
    }
    /// NavigatorUAData::getHighEntropyValues (navigator_ua_data.cc:126-182):
    /// the low-entropy brands, mobile and platform always, then each
    /// requested high-entropy hint (the "ch-ua-high-entropy-values"
    /// permissions policy, default allowlist `*`, allows them: Rechrom
    /// applies no Permissions-Policy header to it), resolved in a posted
    /// task.
    fn getHighEntropyValues(&mut self, hints: Vec<DOMString>) -> IDLResult<HostValue> {
        let (Some(runtime), Some(tasks)) = (self.runtime.as_deref_mut(), self.tasks) else {
            return Err(IDLException::TypeError(
                "getHighEntropyValues requires a script invocation".into(),
            ));
        };
        let metadata = self.metadata;
        let mut values = UADataValues {
            architecture: None,
            bitness: None,
            brands: Some(BrandVersions(&metadata.brand_version_list)),
            formFactors: None,
            fullVersionList: None,
            mobile: Some(metadata.mobile),
            model: None,
            platform: Some(Text(&metadata.platform)),
            platformVersion: None,
            uaFullVersion: None,
            wow64: None,
        };
        for hint in &hints {
            match hint.ToText().as_str() {
                "platformVersion" => values.platformVersion = Some(Text(&metadata.platform_version)),
                "architecture" => values.architecture = Some(Text(&metadata.architecture)),
                "model" => values.model = Some(Text(&metadata.model)),
                "uaFullVersion" => values.uaFullVersion = Some(Text(&metadata.full_version)),
                "bitness" => values.bitness = Some(Text(&metadata.bitness)),
                "fullVersionList" => {
                    values.fullVersionList = Some(BrandVersions(&metadata.brand_full_version_list))
                }
                "wow64" => values.wow64 = Some(metadata.wow64),
                "formFactors" => {
                    values.formFactors =
                        Some(metadata.form_factors.iter().map(|value| Text(value)).collect())
                }
                _ => {}
            }
        }
        let capability = runtime.NewPromiseCapability().map_err(|exception| {
            IDLException::Script(webapi_bindings::idl::ScriptException {
                thrown: None,
                exception: Some(exception),
            })
        })?;
        let resolve = capability.resolve;
        let values = values.IntoIDLValue();
        // execution_context->GetTaskRunner(TaskType::kPermission)->PostTask
        // (resolver->Resolve(values)).
        tasks.EnqueueTaskWithRuntime(
            Box::new(move |runtime, realm| {
                let _ = runtime.Call(realm, &resolve, &HostValue::default(), &[values]);
            }),
            None,
        );
        Ok(capability.promise)
    }
    /// NavigatorUAData::toJSON (navigator_ua_data.cc:184-191).
    fn toJSON(&mut self) -> IDLResult<HostValue> {
        Ok(HostValue::Record(vec![
            ("brands".into(), BrandVersions(&self.metadata.brand_version_list).IntoIDLValue()),
            ("mobile".into(), HostValue::Boolean(self.metadata.mobile)),
            ("platform".into(), HostValue::String(self.metadata.platform.clone())),
        ]))
    }
}

/// Dispatch one generated NavigatorUAData member to the Window's
/// NavigatorUAData.
pub fn DispatchNavigatorUAData(
    ua_data: &mut NavigatorUAData<'_>,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    crate::idl::DispatchNavigatorUAData(ua_data, operation, member, arguments)
}
