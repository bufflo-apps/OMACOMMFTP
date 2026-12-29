/* Internal IPC bridge (v33): withGlobalTauri is off and CSP is
   restricted, so the app talks to Tauri through __TAURI_INTERNALS__
   only. No external script can reach a global Tauri object. */
(function () {
  const internals = window.__TAURI_INTERNALS__;
  async function invoke(cmd, args) {
    if (!internals || typeof internals.invoke !== "function")
      throw new Error("Tauri IPC를 사용할 수 없어요");
    return internals.invoke(cmd, args || {});
  }
  async function listen(event, handler) {
    if (!internals || typeof internals.transformCallback !== "function")
      throw new Error("Tauri 이벤트를 사용할 수 없어요");
    const id = await invoke("plugin:event|listen", {
      event,
      target: { kind: "Any" },
      handler: internals.transformCallback(handler),
    });
    return async () => {
      try { await invoke("plugin:event|unlisten", { event, eventId: id }); }
      catch (e) { /* already gone */ }
    };
  }
  async function closeWindow() {
    return invoke("plugin:window|close", { label: "main" });
  }
  window.OMA_IPC = { invoke, listen, closeWindow };
})();
