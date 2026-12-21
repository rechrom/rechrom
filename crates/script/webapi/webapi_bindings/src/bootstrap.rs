//! Bootstrap WebIDL sources (moved from crates/script/webapi/webapi/src/lib.rs).

// The C++ Web API implementation evaluates these JavaScript source strings
// through its runtime. Keep their source text unchanged while the host bindings
// are ported to Rust; no C++ runtime code is linked or called.

/// The Web IDL runtime the generated bindings call (receiver brand checks,
/// member installers, ECMAScript-to-IDL conversions), at the top of the DOM
/// bootstrap's scope (`ComposeDOMBootstrap`).
pub const IDL_RUNTIME_SOURCE: &str = include_str!("idl_runtime.js");

/// The realm's DOM bootstrap, one strict-mode scope: the Web IDL runtime,
/// each area's generated `BOOTSTRAP_SOURCE` (webidl_codegen, build-script
/// output) in dependency order (events, dom, css, html, window, webgpu,
/// fetch, canvas, webgl), and the runtime's capture of the installed
/// members the host calls (`idlCompleteBootstrap`). `generated` is (area,
/// source).
pub fn ComposeDOMBootstrap(generated: &[(&str, &str)]) -> String {
    let mut source = String::with_capacity(
        IDL_RUNTIME_SOURCE.len()
            + generated.iter().map(|(_, g)| g.len() + 1).sum::<usize>()
            + 128,
    );
    source.push_str("(function() {\n'use strict';\n");
    source.push_str(IDL_RUNTIME_SOURCE);
    for (_, part) in generated {
        source.push_str(part);
        source.push('\n');
    }
    source.push_str("\nidlCompleteBootstrap();\n})()\n");
    source
}

/// The realm's Window bootstrap: SubtleCrypto and CryptoKey
/// (`web_crypto::SUBTLE_CRYPTO_SOURCE`) over the realm global host's
/// `__webcrypto` native, which it captures and removes. `crypto.subtle` is
/// [SecureContext]: the Window answers it only when its URL is potentially
/// trustworthy (SecurityOrigin::IsPotentiallyTrustworthy: https / wss /
/// file, a loopback host; about: and blob: documents by their creator's or
/// inner origin). (The Web Animations API, formerly the hand-written
/// animation_webidl.js, is generated and installed with the DOM bootstrap.)
/// CryptoKey's structured-serialization hooks register through the realm's
/// `__structuredCloneHooks`, which the bootstrap then removes.
pub fn WindowBootstrapSource() -> String {
    format!(
        "(() => {{\n'use strict';\nconst native = globalThis.__webcrypto;\ntry {{ delete globalThis.__webcrypto; }} catch (_) {{}}\n{WINDOW_SECURE_CONTEXT}\n({source})(globalThis, native, isSecureContext);\ntry {{ delete globalThis.__structuredCloneHooks; }} catch (_) {{}}\n}})();\n",
        source = crate::web_crypto::SUBTLE_CRYPTO_SOURCE,
    )
}

/// The Window's secure-context check (LocalDOMWindow::IsSecureContext over
/// its URL's origin).
const WINDOW_SECURE_CONTEXT: &str = r#"const location = globalThis.location;
const isSecureContext = () => {
  let protocol;
  let hostname;
  let href;
  try {
    protocol = String(location.protocol);
    hostname = String(location.hostname);
    href = String(location.href);
  } catch (_) {
    return false;
  }
  const loopback = (host) => host === 'localhost' || host.endsWith('.localhost') ||
    /^127\.\d+\.\d+\.\d+$/.test(host) || host === '[::1]';
  switch (protocol) {
    case 'https:': case 'wss:': case 'file:': case 'about:':
      return true;
    case 'http:': case 'ws:':
      return loopback(hostname);
    case 'blob:': {
      const inner = /^blob:([a-z][a-z0-9+.-]*):\/\/([^/:]*|\[[^\]]*\])/i.exec(href);
      if (!inner) return false;
      const scheme = inner[1].toLowerCase();
      return scheme === 'https' || scheme === 'wss' || ((scheme === 'http' || scheme === 'ws') && loopback(inner[2].toLowerCase()));
    }
    default:
      return false;
  }
};"#;
