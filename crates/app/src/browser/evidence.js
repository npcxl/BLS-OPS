// Fixed read-only probe. No page-to-host channel, network or storage access.
((approved) => {
    if (location.origin !== approved || window !== top || !document.body) return null;
    // Only collect uncaught errors while this approved document is being reviewed.
    // Do not replace console methods or read request payloads/cookies.
    const slot = Symbol.for("bls.ops.recentErrors");
    if (!window[slot]) {
        const errors = [];
        const record = text => {
            if (typeof text !== "string" || !text) return;
            if (errors.length >= 5) errors.shift();
            errors.push(text.slice(0, 180));
        };
        const fail = event => record(event.message);
        const rejected = event => record(event.reason instanceof Error ? event.reason.message : "Unhandled rejection");
        window[slot] = errors;
        window.addEventListener("error", fail);
        window.addEventListener("unhandledrejection", rejected);
        setTimeout(() => {
            window.removeEventListener("error", fail);
            window.removeEventListener("unhandledrejection", rejected);
            delete window[slot];
        }, 60000);
    }
    const errors = Array.isArray(window[slot]) ? window[slot].slice(-5).filter(v => typeof v === "string").map(v => v.slice(0, 180)) : [];
    const resources = performance.getEntriesByType("resource").slice(-60);
    for (const res of resources) {
        if (res.responseStatus >= 400 && errors.length < 8) {
            errors.push(res.initiatorType + " HTTP " + res.responseStatus);
        }
    }
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    let text = "";
    for (let i=0; i<2400 && text.length<3000 && walker.nextNode(); ++i) {
        const el = walker.currentNode.parentElement;
        if (!el || el.closest("script,style,form,template,noscript,input,select,textarea,[contenteditable],[hidden],[aria-hidden=true],[role=textbox],[data-private],[data-secret],[data-sensitive]")) continue;
        const fragment = walker.currentNode.nodeValue.slice(0, 2048).trim();
        if (!fragment || !el.getClientRects().length) continue;
        const style = getComputedStyle(el);
        if (style.visibility !== "visible" || style.opacity === "0") continue;
        text += fragment.replace(/\s+/g," ") + "\n";
    }
    return { origin: location.origin, title: document.title.slice(0,200), text: text.slice(0,3000), errors };
})(__APPROVED_ORIGIN__)
