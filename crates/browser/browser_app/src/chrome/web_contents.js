// Installed once, only in the browser UI's own Window.
(native => {
    'use strict';
    class HTMLWebContentsElement extends HTMLElement {}
    for (const [name, method] of Object.entries(native)) {
        Object.defineProperty(HTMLWebContentsElement.prototype, name, {
            value: method, configurable: true, writable: true
        });
    }
    customElements.define('web-contents', HTMLWebContentsElement);

    const content = document.getElementById('content');
    const address = document.getElementById('address');
    // Panel buttons can be replaced while the browser Page stays alive.
    function activate(event) {
        if (!event.isTrusted || event.defaultPrevented || event.button !== 0) return;
        switch (event.target.closest('button')?.id) {
            case 'back':
                content.goBack();
                break;
            case 'forward':
            case 'panel-forward':
                content.goForward();
                break;
            case 'reload':
            case 'panel-reload':
                if (content.isLoading()) content.stop();
                else content.reload();
                break;
            case 'panel-home':
                content.navigate('about:home');
                break;
            default:
                return;
        }
        event.preventDefault();
    }
    document.getElementById('navigation').addEventListener('click', activate);
    document.getElementById('panel')?.addEventListener('click', activate);
    address.addEventListener('keydown', event => {
        if (!event.isTrusted || event.defaultPrevented) return;
        if (event.key !== 'Enter' || event.isComposing || event.keyCode === 229) return;
        event.preventDefault();
        const text = address.value;
        if (text.trim()) content.navigate(text);
    });
})
