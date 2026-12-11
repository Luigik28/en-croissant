// Fork (sezione web): nel browser non c'è Tauri. Le librerie di Tauri chiamano il backend
// attraverso `window.__TAURI_INTERNALS__`; qui lo si definisce in modo che i comandi vadano al
// server dell'app (POST /api/invoke), che li passa allo stesso gestore della finestra desktop.
// Così il codice esistente (`commands.*` dei collegamenti generati, Coach, analisi) funziona
// anche qui. Il server accetta solo un elenco chiuso di comandi (src-tauri/src/web/server.rs).
//
// Gli eventi in diretta non arrivano alla pagina web: l'avanzamento si legge con `getProgress` e
// `studyStatus`. Le registrazioni agli eventi riescono ma restano mute.

type Callback = (payload: unknown) => void;

const callbacks = new Map<number, Callback>();
let nextId = 1;

/** Errore di rete o del server, distinto dagli errori dei comandi (che restano valori JSON). */
export class WebInvokeError extends Error {}

async function httpInvoke(cmd: string, args: unknown): Promise<unknown> {
    let res: Response;
    try {
        res = await fetch("/api/invoke", {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            credentials: "same-origin",
            body: JSON.stringify({ cmd, args: args ?? {} }),
        });
    } catch (e) {
        throw new WebInvokeError(`Il Mac non risponde: ${String(e)}`);
    }
    if (res.status === 401) {
        window.location.href = "/login";
        throw new WebInvokeError("Sessione scaduta");
    }
    const text = await res.text();
    const body = text ? JSON.parse(text) : null;
    if (res.ok) return body;
    // Errore del comando (Result::Err): come nella finestra dell'app, il valore così com'è, così
    // i collegamenti generati lo restituiscono come { status: "error", error }.
    if (res.status === 422) throw body;
    throw new WebInvokeError(body?.message ?? `Errore ${res.status} (${cmd})`);
}

function localInvoke(cmd: string, args: Record<string, unknown> | undefined): unknown {
    switch (cmd) {
        case "plugin:event|listen":
            return nextId++;
        case "plugin:event|unlisten":
        case "plugin:event|emit":
        case "plugin:event|emit_to":
            return null;
        case "plugin:log|log":
            console.log("[app]", args?.message);
            return null;
        default:
            throw new WebInvokeError(`Non disponibile nella sezione web: ${cmd}`);
    }
}

export function installTauriShim() {
    const w = window as unknown as Record<string, unknown>;
    w.__TAURI_INTERNALS__ = {
        invoke: (cmd: string, args?: Record<string, unknown>) => {
            if (cmd.startsWith("plugin:")) {
                try {
                    return Promise.resolve(localInvoke(cmd, args));
                } catch (e) {
                    return Promise.reject(e);
                }
            }
            return httpInvoke(cmd, args);
        },
        transformCallback: (callback: Callback) => {
            const id = nextId++;
            callbacks.set(id, callback);
            return id;
        },
        unregisterCallback: (id: number) => {
            callbacks.delete(id);
        },
        runCallback: (id: number, data: unknown) => {
            callbacks.get(id)?.(data);
        },
        convertFileSrc: (path: string) => path,
        metadata: {
            currentWindow: { label: "web" },
            currentWebview: { windowLabel: "web", label: "web" },
        },
        plugins: { path: { sep: "/", delimiter: ":" } },
    };
    w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
}
