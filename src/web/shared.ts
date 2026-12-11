// Fork (sezione web): impostazioni che il desktop passa alla pagina web (WebServerSync.tsx).
import type { Engine } from "@/utils/engines";

export type SharedState = {
    /** Valori del localStorage del desktop (account, AI, report, piano di studi, scacchiera). */
    storage: Record<string, string>;
    /** Motori configurati nell'app (percorsi sul Mac). */
    engines: Engine[];
    /** Cartella dei database delle partite. */
    databasesDir: string | null;
};

/** Chiavi del localStorage copiate nella pagina web. */
export const SHARED_KEYS = [
    "sessions",
    "coach-settings",
    "report-settings",
    "study-settings",
    "piece-set",
    "board-image",
    "i18nextLng",
] as const;
