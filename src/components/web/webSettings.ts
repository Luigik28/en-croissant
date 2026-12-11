// Fork (sezione web): impostazioni del server web dell'app (Impostazioni → Sezione web).
import { atomWithStorage } from "jotai/utils";

export type WebSettings = {
    /** Server acceso all'avvio dell'app. */
    enabled: boolean;
    port: number;
    /** Password chiesta dalla pagina web (resta solo su questo Mac). */
    password: string;
};

export const webSettingsAtom = atomWithStorage<WebSettings>(
    "web-settings",
    { enabled: false, port: 7777, password: "" },
    undefined,
    // Letta subito: WebServerSync deve sapere all'avvio se accendere il server.
    { getOnInit: true },
);
