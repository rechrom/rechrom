use super::*;
use document_loader::DocumentLoadBudget;
use dom::DOM;
use loader_fetch_base::IResourceFetchEngine;
use loader_network::{URLLoadOperation, URLLoader, URLResponse};
use loader_network::{URLRequest, URLWakeCallback};
use std::io;
use std::{cell::RefCell, rc::Rc};

struct Pending;
impl URLLoadOperation for Pending {
    fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
        Ok(None)
    }
}

struct Loader;
impl URLLoader for Loader {
    fn Load(&mut self, _: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        Ok(Box::new(Pending))
    }
}

#[test]
fn document_commit_rejects_a_foreign_or_retired_script_window() {
    struct Window(std::cell::Cell<bool>);
    impl LoaderScriptExecutor for Window {
        fn IsCurrent(&self) -> bool {
            self.0.get()
        }
        fn SetModuleCompilationWake(&self, _: Option<URLWakeCallback>) {
            panic!("rejected commit must not install a wake callback");
        }
    }
    struct Services(ScriptExecutor);
    impl LoaderParserServices for Services {
        fn ScriptExecutor(&self) -> Option<ScriptExecutor> {
            Some(self.0.clone())
        }
        fn CreateDocumentPipeline(
            self: Box<Self>,
            _: Rc<RefCell<DOM>>,
            _: Rc<dyn IResourceFetchEngine>,
            _: &str,
        ) -> io::Result<Box<dyn LoaderDocumentPipeline>> {
            panic!("rejected commit must not build a parser");
        }
    }

    let installed = Rc::new(Window(true.into()));
    let other = Rc::new(Window(true.into()));
    let commit = |window: &Rc<Window>| {
        let resources = crate::fetch::resource_fetch_engine_with_transport(
            Rc::new(RefCell::new(Loader)),
            String::new(),
        );
        let mut engine = default_loader_engine(resources);
        engine
            .Apply(LoaderMutation::SetWakeCallback(std::sync::Arc::new(|| {})))
            .unwrap();
        engine
            .Apply(LoaderMutation::PrepareSuppliedDocument)
            .unwrap();
        let document = Rc::new(RefCell::new(DOM::new()));
        let result = engine.Apply(LoaderMutation::DocumentCommitted(LoaderCommittedDocument {
            installation: Some(LoaderDocumentWindowInstallation {
                script_executor: Some(Rc::downgrade(&installed) as ScriptExecutor),
            }),
            services: LoaderDocumentServices {
                document: document.clone(),
                parser: Box::new(Services(Rc::downgrade(window) as ScriptExecutor)),
            },
        }));
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Other);
        assert_eq!(Rc::strong_count(&document), 1);
        assert!(!engine.Query().HasCommittedDocument());
        assert_eq!(Rc::weak_count(&installed), 0);
    };
    commit(&other);
    installed.0.set(false);
    commit(&installed);
}

#[test]
fn owns_one_document_open_lifecycle() {
    let resources = crate::fetch::resource_fetch_engine_with_transport(
        Rc::new(RefCell::new(Loader)),
        String::new(),
    );
    let mut engine = default_loader_engine(resources);
    assert_eq!(
        engine
            .Apply(LoaderMutation::Open {
                request: URLRequest {
                    url: "https://example.test/".into(),
                    ..Default::default()
                },
                budget: DocumentLoadBudget::default(),
            })
            .unwrap(),
        vec![LoaderEffect::LoadingStarted]
    );
    assert!(engine.Query().IsLoading());
    assert!(engine.Apply(LoaderMutation::AdoptDocument).is_err());
    engine.Apply(LoaderMutation::Stop).unwrap();

    let resources = crate::fetch::resource_fetch_engine_with_transport(
        Rc::new(RefCell::new(Loader)),
        String::new(),
    );
    let mut engine = default_loader_engine(resources);
    assert_eq!(
        engine.Apply(LoaderMutation::AdoptDocument).unwrap(),
        vec![LoaderEffect::DocumentStarted]
    );
    assert!(engine.Query().HasCommittedDocument());
    assert!(engine.Apply(LoaderMutation::AdoptDocument).is_err());
    let adopted = engine.Query().DocumentOwners();
    let effects = engine
        .Apply(LoaderMutation::Open {
            request: URLRequest {
                url: "https://other.test/".into(),
                ..Default::default()
            },
            budget: DocumentLoadBudget::default(),
        })
        .unwrap();
    assert_eq!(effects, vec![LoaderEffect::LoadingStarted]);
    assert!(!Rc::ptr_eq(
        &adopted.navigation,
        &engine.Query().DocumentOwners().navigation
    ));
}
