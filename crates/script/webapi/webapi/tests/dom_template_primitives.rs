use dom::dom_mutation::ApplyDOMMutations;
use javascript::{
    javascript_runtime::JavaScriptRuntime, quickjs_javascript_runtime::QuickJsJavaScriptRuntime,
};
use std::{cell::RefCell, rc::Rc};
use webapi::{dom_bindings::DOMJavaScriptBindings, realm_global::WindowJavaScriptBindings};

struct NoNetwork;
impl loader::fetch::xhr_transport::XMLHttpRequestTransport for NoNetwork {
    fn Start(
        &mut self,
        _: &loader::fetch::xhr_transport::XMLHttpRequestData,
    ) -> std::io::Result<Box<dyn loader::fetch::xhr_transport::XMLHttpRequestOperation>> {
        Err(std::io::Error::other("fixture has no network"))
    }
}
fn run(script: &str) {
    let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
        "<main id=root><p id=source data-first=one title=two>text<!--marker--><b>bold</b></p><template id=template><section data-part=x><span>template text</span></section><template><i>nested</i></template></template><svg id=svg viewBox='0 0 10 10' xlink:href='#shape'></svg><div id=host></div></main>",
    )));
    let changed = document.clone();
    let dom = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
        document,
        Box::new(move |mutation| {
            ApplyDOMMutations(
                changed.borrow_mut().GetDocumentMut(),
                std::slice::from_ref(mutation),
            );
        }),
    )));
    let window = Rc::new(RefCell::new(WindowJavaScriptBindings::new(
        dom,
        Box::new(NoNetwork),
        "fixture".into(),
        None,
    )));
    let mut runtime = QuickJsJavaScriptRuntime::new();
    let realm = runtime.CreateRealm(window);
    for (source, name) in [
        (webapi::DOMBootstrapSource().to_owned(), "dom-webidl"),
        (webapi::WindowBootstrapSource(), "window-webidl"),
    ] {
        let result = runtime.Evaluate(&realm, &source, name);
        assert!(result.Succeeded(), "{name}: {:?}", result.exception);
    }
    let result = runtime.Evaluate(
        &realm,
        &format!("function check(v,m){{if(!v)throw Error(m)}};{script}"),
        "dom-template-primitives.js",
    );
    assert!(result.Succeeded(), "{:?}", result.exception);
}
#[test]
fn element_factories_validate_names_before_creating_nodes() {
    run(r#"
        const equal = (actual, expected, message) => check(actual === expected, message);
        for (const [create, name] of [
            [() => document.createElement("<iframe name='child'>"), 'InvalidCharacterError'],
            [() => document.createElement('bad tag', {}), 'InvalidCharacterError'],
            [() => document.createElementNS('urn:test', 'p:1bad'), 'InvalidCharacterError'],
            [() => document.createElementNS(null, 'p:valid'), 'NamespaceError'],
        ]) {
            let caught;
            try { create(); } catch (error) { caught = error; }
            check(caught instanceof DOMException, 'invalid element must throw a DOMException');
            equal(caught.name, name, 'element creation exception');
        }
        equal(document.createElement('A=B').localName, 'a=b', 'HTML name');
        const el = document.createElementNS('urn:test', 'p:Valid:ignored');
        equal(el.localName, 'Valid', 'local name');
        equal(el.prefix, 'p', 'prefix');
        equal(el.namespaceURI, 'urn:test', 'custom namespace');
        equal(el.tagName, 'p:Valid', 'qualified name');
        equal(el.nodeName, el.tagName, 'node name');
        const xhtml = 'http://www.w3.org/1999/xhtml';
        equal(document.createElementNS(xhtml, 'p:Abc').tagName, 'P:ABC', 'HTML tag name');
        const xml = document.implementation.createDocument(xhtml, 'p:Abc', null);
        equal(xml.documentElement.tagName, 'p:Abc', 'XML tag name');
        equal(Node.prototype.lookupNamespaceURI.call(xml, 'p'), xhtml, 'document element');
        equal(xml.lookupPrefix(xhtml), 'p', 'document prefix');
        const child = document.createElementNS(null, 'child');
        const declarations = 'http://www.w3.org/2000/xmlns/';
        el.setAttributeNS(declarations, 'xmlns', 'urn:default');
        el.appendChild(child);
        equal(child.lookupNamespaceURI(''), 'urn:default', 'empty prefix');
        equal(child.lookupNamespaceURI('p'), 'urn:test', 'parent prefix');
        child.setAttributeNS(declarations, 'xmlns', '');
        check(child.isDefaultNamespace(null), 'empty declaration stops lookup');
        const attr = child.getAttributeNode('xmlns');
        equal(attr.lookupPrefix('urn:test'), 'p', 'attached attribute');
        child.removeAttributeNS(declarations, 'xmlns');
        equal(attr.lookupPrefix('urn:test'), null, 'detached attribute');
    "#);
}

#[test]
fn element_has_attributes_uses_live_source_list() {
    run(r#"
        const e=document.createElement('div');
        check(!e.hasAttributes(),'empty');e.setAttribute('id','x');check(e.hasAttributes(),'added');
        e.removeAttribute('id');check(!e.hasAttributes(),'removed');
        let threw=false;try{Element.prototype.hasAttributes.call(document)}catch(e){threw=e instanceof TypeError}check(threw,'brand');
    "#);
}
#[test]
fn element_attribute_names_are_qualified_ordered_snapshots() {
    run(r#"
        const e=document.getElementById('source'), names=e.getAttributeNames();
        check(Array.isArray(names)&&names.join(',')==='id,data-first,title','ordered array');
        e.setAttribute('data-first','changed');e.setAttribute('length','value');e.removeAttribute('title');
        check(e.getAttributeNames().join(',')==='id,data-first,length','stable update ordering');
        check(names.join(',')==='id,data-first,title'&&names!==e.getAttributeNames(),'snapshot');
        check(document.getElementById('svg').getAttributeNames().join(',')==='id,viewBox,xlink:href','qualified SVG names');
        let threw=false;try{Element.prototype.getAttributeNames.call(document)}catch(e){threw=e instanceof TypeError}check(threw,'brand');
    "#);
}
#[test]
fn document_import_node_clones_into_destination_owner() {
    run(r#"
        const source=document.getElementById('source'), dest=document.implementation.createHTMLDocument('target');
        const shallow=dest.importNode(source), deep=dest.importNode(source,1);
        check(shallow!==source&&shallow.ownerDocument===dest&&shallow.parentNode===null&&!shallow.hasChildNodes(),'shallow default');
        check(deep.ownerDocument===dest&&deep.textContent===source.textContent&&deep.children[0]!==source.children[0],'deep clone');
        for(const n of deep.childNodes)check(n.ownerDocument===dest,'descendant owner');
        check(source.ownerDocument===document&&source.parentNode.id==='root','source unchanged');
        deep.id='copy';check(source.id==='source','independent attrs');
        dest.body.appendChild(deep);check(deep.parentNode===dest.body,'insert imported');
        const clone=deep.cloneNode(true);check(clone.ownerDocument===dest&&clone.firstChild.ownerDocument===dest,'clone retains owner');
    "#);
}
#[test]
fn document_import_node_preserves_nested_template_contents_and_fragments() {
    run(r#"
        const source=document.getElementById('template'), dest=document.implementation.createHTMLDocument();
        const shallow=dest.importNode(source), deep=dest.importNode(source,true), fragment=dest.importNode(source.content,true);
        check(!shallow.content.hasChildNodes()&&shallow.content!==source.content,'shallow template');
        check(deep.content.firstChild!==source.content.firstChild&&deep.content.firstChild.firstChild.textContent==='template text','deep template');
        check(deep.content.lastChild.content.firstChild.textContent==='nested','nested template');
        check(fragment.nodeType===11&&fragment.ownerDocument===dest&&fragment.firstChild.ownerDocument===dest,'fragment ownership');
        check(source.content.childNodes.length===2&&fragment.childNodes.length===2,'source fragment unchanged');
        dest.body.appendChild(fragment);check(fragment.childNodes.length===0&&dest.body.firstChild.tagName==='SECTION','fragment insertion');
    "#);
}
#[test]
fn document_import_node_rejects_documents_shadow_roots_and_invalid_receivers() {
    run(r#"
        const root=document.getElementById('host').attachShadow({mode:'open'});
        for(const n of [document,root]){let threw=false;try{document.importNode(n,true)}catch(e){threw=e instanceof DOMException&&e.name==='NotSupportedError'}check(threw,'not supported');}
        for(const call of [()=>document.importNode(),()=>document.importNode({}),()=>Document.prototype.importNode.call(document.body,document.body)]){
          let threw=false;try{call()}catch(e){threw=e instanceof TypeError}check(threw,'webidl type check');
        }
    "#);
}
#[test]
fn import_options_and_attribute_overrides_keep_source_semantics() {
    run(r#"
        const e=document.getElementById('source');
        Object.defineProperty(e,'attributes',{value:[],configurable:true});
        check(e.hasAttributes()&&e.getAttributeNames().join(',')==='id,data-first,title','native list ignores wrapper override');
        check(document.importNode(e,{selfOnly:true}).childNodes.length===0,'selfOnly');
        check(document.importNode(e,{}).childNodes.length===e.childNodes.length,'dictionary deep default');
        check(document.importNode(e,null).childNodes.length===e.childNodes.length,'null dictionary');
        e.expando=123;const clone=document.importNode(e,true);check(clone.expando===undefined,'new wrapper does not copy expando');
        let unsupported=false;try{document.importNode(e,{customElementRegistry:customElements})}catch(e){unsupported=e.name==='NotSupportedError'}check(unsupported,'explicit registry gap fails clearly');
    "#);
}

#[test]
fn import_node_brand_checks_use_source_identity_after_prototype_changes() {
    run(r#"
        for(const call of [()=>Element.prototype.hasAttributes.call(window),()=>Element.prototype.getAttributeNames.call(window),()=>Document.prototype.importNode.call(window,document.body)]){let threw=false;try{call()}catch(e){threw=e instanceof TypeError}check(threw,'global object incompatible receiver');}
        const e=document.getElementById('source');Object.setPrototypeOf(e,null);
        const copy=document.importNode(e,true);check(copy.localName==='p'&&copy.textContent==='textbold','native element remains valid');
        const root=document.getElementById('host').attachShadow({mode:'open'});Object.setPrototypeOf(root,DocumentFragment.prototype);
        let unsupported=false;try{document.importNode(root)}catch(e){unsupported=e instanceof DOMException&&e.name==='NotSupportedError'}check(unsupported,'native shadow-root identity');
        const dest=document.implementation.createHTMLDocument();Object.setPrototypeOf(dest,null);
        check(Document.prototype.importNode.call(dest,copy).ownerDocument===dest,'native document receiver');
    "#);
}
