use super::*;

impl crate::embedder::frame::doors::LocalFrameClient for RoutedClients {
    fn Navigate(&self, request: Rc<FrameLoadRequest>, policy: NavigationPolicy) {
        self.Emit(HostMutation::Navigate(request, policy));
    }
    fn NavigateDroppedURL(&self, url: &str, foreground: bool, user_activation: bool) {
        self.Emit(HostMutation::NavigateDroppedURL {
            url,
            foreground,
            user_activation,
        });
    }
    fn StopAllLoaders(&self, events: &dyn DefaultActionsHost) {
        self.Emit(HostMutation::StopAllLoaders(events));
    }
    fn PrepareFormNavigation(
        &self,
        target: &FrameNavigationTarget,
        events: &dyn DefaultActionsHost,
    ) -> bool {
        let mut result = false;
        self.Emit(HostMutation::PrepareFormNavigation(
            target,
            events,
            &mut result,
        ));
        result
    }
    fn DocumentReferrerPolicy(&self) -> ReferrerPolicy {
        self.client.DocumentReferrerPolicy()
    }
    fn ReportPartitioningBlobURLIssue(&self, url: &str) {
        self.Emit(HostMutation::ReportPartitioningBlobURLIssue(url));
    }
    fn DidChangeInitialScrollState(&self) {
        self.Emit(HostMutation::DidChangeInitialScrollState);
    }
    fn PrefetchDNS(&self, url: &str) {
        self.Emit(HostMutation::PrefetchDNS(url));
    }
}

impl IAnchorNavigationClient for RoutedClients {
    fn FindOrCreateFrameForNavigation(
        &self,
        request: &Rc<FrameLoadRequest>,
        target: &str,
    ) -> AnchorNavigationLookup {
        use AnchorNavigationLookup as Lookup;
        let mut result = Lookup::Denied;
        self.Emit(HostMutation::FindOrCreateFrameForNavigation(
            request,
            target,
            &mut result,
        ));
        match result {
            Lookup::Ready(target) => Lookup::Ready(Rc::new(Target(self.this.clone(), target))),
            Lookup::Pending(pending) => {
                Lookup::Pending(Rc::new(Pending(self.this.clone(), pending)))
            }
            Lookup::Denied => Lookup::Denied,
        }
    }
    fn DownloadURL(&self, request: Rc<ResourceRequest>) {
        self.Emit(HostMutation::DownloadURL(request));
    }
    fn FetchLinkAuditPing(
        &self,
        invocation: Option<&dyn ScriptInvocation>,
        request: Rc<ResourceRequest>,
    ) {
        self.Emit(HostMutation::FetchLinkAuditPing(invocation, request));
    }
    fn DispatchNavigateEvent(
        &self,
        invocation: &dyn ScriptInvocation,
        params: DownloadNavigateEventParams,
    ) -> NavigateDispatchResult {
        let mut result = NavigateDispatchResult::Abort;
        self.Emit(HostMutation::DispatchNavigateEvent(
            invocation,
            params,
            &mut result,
        ));
        result
    }
    fn InformAboutCanceledNavigationDropped(&self, invocation: &dyn ScriptInvocation) {
        self.Emit(HostMutation::InformAboutCanceledNavigationDropped(
            invocation,
        ));
    }
    fn InitiatorStateToken(&self) -> [u64; 2] {
        self.client.InitiatorStateToken()
    }
}

// HTMLAnchorElement::NavigateToHyperlink resumes after window creation.
// A target resolved earlier must still use the receiver installed at navigation.
struct Pending(Weak<RoutedClients>, Rc<dyn AnchorNavigationPending>);
impl AnchorNavigationPending for Pending {
    fn Resume(&self, continuation: Box<dyn FnOnce(Option<Rc<dyn AnchorNavigationTarget>>)>) {
        let clients = self.0.clone();
        self.1.Resume(Box::new(move |target| {
            continuation(
                target.map(|target| {
                    Rc::new(Target(clients, target)) as Rc<dyn AnchorNavigationTarget>
                }),
            )
        }));
    }
}
struct Target(Weak<RoutedClients>, Rc<dyn AnchorNavigationTarget>);
impl AnchorNavigationTarget for Target {
    fn IsCurrentFrame(&self) -> bool {
        self.1.IsCurrentFrame()
    }
    fn NavigateStandard(&self, request: Rc<FrameLoadRequest>) {
        self.NavigateStandardWithInvocation(request, None);
    }
    fn NavigateStandardWithInvocation(
        &self,
        request: Rc<FrameLoadRequest>,
        invocation: Option<&dyn ScriptInvocation>,
    ) {
        if let Some(clients) = self.0.upgrade() {
            clients.Emit(HostMutation::NavigateStandard(
                &*self.1, request, invocation,
            ));
        }
    }
}
