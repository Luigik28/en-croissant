// Fornitori di AI per il Coach (fork): server locali e servizi cloud, tutti compatibili con
// l'API OpenAI (`/chat/completions`, `/models`). Le chiamate partono dal backend Rust.

export type ProviderId =
    | "lmstudio"
    | "ollama"
    | "gemini"
    | "groq"
    | "openrouter"
    | "mistral"
    | "custom";

export type ProviderPreset = {
    /** Nome mostrato; per "custom" si usa la traduzione. */
    label: string;
    group: "local" | "cloud" | "other";
    url: string;
    /** Modello predefinito; vuoto = si sceglie dopo "Verifica connessione". */
    model: string;
    needsKey: boolean;
    /** Pagina dove creare la chiave. */
    keyUrl?: string;
    /** Indirizzo che verifica la chiave, se l'elenco dei modelli è pubblico (OpenRouter). */
    keyCheckPath?: string;
    /** `reasoning_effort` da inviare: "none" spegne il thinking di Gemma in LM Studio, "low" limita
     *  il ragionamento di Gemini. Assente = non inviato. */
    reasoningEffort?: string;
    /** Margine per la risposta: i modelli cloud con ragionamento consumano token anche lì. */
    maxTokens: number;
    /** Modelli da preferire, in ordine, quando il modello scelto non è disponibile. */
    preferred?: string[];
    /** Quali modelli mostrare (per esempio solo i gratuiti di OpenRouter). */
    modelFilter?: (id: string) => boolean;
};

export const PROVIDER_IDS: ProviderId[] = [
    "lmstudio",
    "ollama",
    "gemini",
    "groq",
    "openrouter",
    "mistral",
    "custom",
];

export const PROVIDERS: Record<ProviderId, ProviderPreset> = {
    lmstudio: {
        label: "LM Studio",
        group: "local",
        url: "http://localhost:1234/v1",
        model: "google/gemma-4-12b-qat",
        needsKey: false,
        reasoningEffort: "none",
        maxTokens: 400,
    },
    ollama: {
        label: "Ollama",
        group: "local",
        url: "http://localhost:11434/v1",
        model: "",
        needsKey: false,
        maxTokens: 400,
        preferred: ["gemma"],
    },
    gemini: {
        label: "Google Gemini",
        group: "cloud",
        url: "https://generativelanguage.googleapis.com/v1beta/openai",
        model: "",
        needsKey: true,
        keyUrl: "https://aistudio.google.com/apikey",
        // Gemini ragiona prima di rispondere e i token del ragionamento contano in max_tokens:
        // ragionamento basso (circa 1.000 token) e margine ampio, se no la risposta arriva vuota.
        reasoningEffort: "low",
        maxTokens: 4096,
        preferred: ["flash"],
    },
    groq: {
        label: "Groq",
        group: "cloud",
        url: "https://api.groq.com/openai/v1",
        model: "",
        needsKey: true,
        keyUrl: "https://console.groq.com/keys",
        maxTokens: 1000,
        preferred: ["gpt-oss-120b", "llama-3.3-70b"],
    },
    openrouter: {
        label: "OpenRouter",
        group: "cloud",
        url: "https://openrouter.ai/api/v1",
        model: "",
        needsKey: true,
        keyUrl: "https://openrouter.ai/settings/keys",
        keyCheckPath: "/key",
        maxTokens: 1000,
        modelFilter: (id) => id.endsWith(":free"),
    },
    mistral: {
        label: "Mistral",
        group: "cloud",
        url: "https://api.mistral.ai/v1",
        model: "mistral-small-latest",
        needsKey: true,
        keyUrl: "https://console.mistral.ai/api-keys",
        maxTokens: 1000,
        preferred: ["mistral-medium-latest", "mistral-small-latest"],
    },
    custom: {
        label: "",
        group: "other",
        url: "",
        model: "",
        needsKey: false,
        maxTokens: 1000,
    },
};

/** Impostazioni salvate per un fornitore. */
export type ProviderSettings = { url: string; model: string; apiKey: string };

/** Server sul computer stesso: solo a questi si inviano i nomi dei giocatori. */
export function isLocalUrl(url: string): boolean {
    try {
        const host = new URL(url.trim()).hostname;
        return ["localhost", "127.0.0.1", "[::1]", "::1"].includes(host);
    } catch {
        return false;
    }
}

/** Modelli da mostrare per il fornitore, in ordine alfabetico. */
export function visibleModels(id: ProviderId, models: string[]): string[] {
    const filter = PROVIDERS[id].modelFilter;
    return (filter ? models.filter(filter) : models).slice().sort();
}

/**
 * Modello da usare dopo una verifica: quello scelto se disponibile, altrimenti il più recente
 * che contiene uno dei nomi preferiti (meglio se stabile: non "lite", "preview" o sperimentale),
 * altrimenti il primo dell'elenco.
 */
export function pickModel(id: ProviderId, current: string, models: string[]): string {
    if (models.length === 0 || models.includes(current)) return current;
    const sorted = models.slice().sort();
    for (const p of PROVIDERS[id].preferred ?? []) {
        const found = sorted.filter((m) => m.includes(p));
        const stable = found.filter((m) => !/lite|preview|exp/.test(m));
        const best = (stable.length > 0 ? stable : found).at(-1);
        if (best) return best;
    }
    return sorted[0];
}
