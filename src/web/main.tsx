// Fork (sezione web): punto d'ingresso di web.html. Prima di caricare l'interfaccia:
// 1. installa il ponte verso il server dell'app (tauriShim.ts);
// 2. copia le impostazioni del desktop nel localStorage di questa pagina, così gli atomi
//    dell'app (account, AI, report, scacchiera) leggono gli stessi valori del desktop.
import type { SharedState } from "./shared";
import { installTauriShim } from "./tauriShim";

installTauriShim();

async function start() {
  const res = await fetch("/api/shared", { credentials: "same-origin" });
  if (res.status === 401) {
    window.location.href = "/login";
    return;
  }
  const shared = (await res.json()) as Partial<SharedState>;
  for (const [key, value] of Object.entries(shared.storage ?? {})) {
    if (typeof value === "string") localStorage.setItem(key, value);
  }
  const { renderWebApp } = await import("./WebApp");
  renderWebApp({
    storage: shared.storage ?? {},
    engines: shared.engines ?? [],
    databasesDir: shared.databasesDir ?? null,
  });
}

start().catch((e) => {
  document.body.innerHTML = `<p style="color:#fa5252;font-family:system-ui;padding:16px">Errore: ${String(e)}</p>`;
});
