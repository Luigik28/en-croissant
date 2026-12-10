import { expect, test } from "vitest";
import {
    addAi,
    aiList,
    aiSettings,
    type CoachConfig,
    defaultAi,
    llmSettings,
    newAi,
    removeAi,
    repeatedFailure,
    setDefaultAi,
    updateAi,
} from "./coach";
import {
    BUILTIN_URL,
    isLocalUrl,
    pickModel,
    REASONING_MAX_TOKENS,
    visibleModels,
} from "./providers";

test("i nomi dei giocatori vanno solo ai server sul computer", () => {
    expect(isLocalUrl("http://localhost:1234/v1")).toBe(true);
    expect(isLocalUrl("http://127.0.0.1:11434/v1")).toBe(true);
    expect(isLocalUrl("https://api.groq.com/openai/v1")).toBe(false);
    expect(isLocalUrl("non un indirizzo")).toBe(false);
    // L'AI integrata gira sul computer, ma è allenata senza nomi e non li riceve.
    expect(isLocalUrl(BUILTIN_URL)).toBe(true);
    expect(aiSettings(newAi("builtin", "AI integrata")).sharePlayerNames).toBe(false);
});

test("scelta del modello dopo la verifica", () => {
    const gemini = [
        "gemini-2.0-flash",
        "gemini-2.5-flash",
        "gemini-2.5-flash-lite",
        "gemini-3-flash-preview",
        "gemini-2.5-pro",
    ];
    // Il più recente stabile che contiene "flash".
    expect(pickModel("gemini", "", gemini)).toBe("gemini-2.5-flash");
    // Il modello scelto resta se è disponibile.
    expect(pickModel("gemini", "gemini-2.5-pro", gemini)).toBe("gemini-2.5-pro");
    expect(pickModel("groq", "", ["llama-3.1-8b-instant", "openai/gpt-oss-120b"])).toBe(
        "openai/gpt-oss-120b",
    );
    // Nessun preferito: il primo in ordine alfabetico.
    expect(pickModel("custom", "", ["b", "a"])).toBe("a");
    expect(pickModel("custom", "x", [])).toBe("x");
});

test("OpenRouter mostra solo i modelli gratuiti", () => {
    expect(visibleModels("openrouter", ["a/b", "c/d:free", "e/f:free"])).toEqual([
        "c/d:free",
        "e/f:free",
    ]);
    expect(visibleModels("groq", ["z", "a"])).toEqual(["a", "z"]);
});

test("impostazioni precedenti convertite in schede", () => {
    // Solo LM Studio, salvato prima dei fornitori.
    const old: CoachConfig = { url: "http://localhost:9999/v1", model: "qwen", level: "beginner" };
    const { ais, defaultId } = aiList(old);
    expect(ais).toHaveLength(1);
    expect(ais[0]).toMatchObject({
        type: "lmstudio",
        url: "http://localhost:9999/v1",
        model: "qwen",
    });
    expect(defaultId).toBe(ais[0].id);

    // Con i fornitori: LM Studio sempre, più quelli configurati; resta predefinito quello scelto.
    const withCloud: CoachConfig = {
        level: "beginner",
        provider: "groq",
        providers: {
            groq: {
                url: "https://api.groq.com/openai/v1",
                model: "openai/gpt-oss-120b",
                apiKey: "gsk_1",
            },
            mistral: { url: "https://api.mistral.ai/v1", model: "", apiKey: "" },
        },
    };
    const converted = aiList(withCloud);
    expect(converted.ais.map((a) => a.type)).toEqual(["lmstudio", "groq"]);
    expect(defaultAi(withCloud)?.type).toBe("groq");
});

test("elenco delle AI: stesso fornitore più volte, stellina e rimozione", () => {
    let config: CoachConfig = { level: "beginner", ais: [] };
    expect(defaultAi(config)).toBeNull();
    expect(llmSettings(config)).toBeNull();

    // La prima aggiunta diventa predefinita.
    const g1 = {
        ...newAi("gemini", "Gemini veloce"),
        id: "g1",
        model: "gemini-2.5-flash",
        apiKey: " k ",
    };
    const g2 = { ...newAi("gemini", "Gemini pro"), id: "g2", model: "gemini-2.5-pro" };
    const lm = { ...newAi("lmstudio", "LM Studio"), id: "lm" };
    config = addAi(addAi(addAi(config, g1), g2), lm);
    expect(aiList(config).ais.map((a) => a.id)).toEqual(["g1", "g2", "lm"]);
    expect(defaultAi(config)?.id).toBe("g1");

    // Impostazioni inviate a Rust per l'AI cloud: chiave pulita, niente nomi, ragionamento basso.
    const s = llmSettings(config)!;
    expect(s.url).toBe("https://generativelanguage.googleapis.com/v1beta/openai");
    expect(s.apiKey).toBe("k");
    expect(s.sharePlayerNames).toBe(false);
    expect(s.reasoningEffort).toBe("low");

    // Stellina su LM Studio.
    config = setDefaultAi(config, "lm");
    const local = llmSettings(config)!;
    expect(local.apiKey).toBeNull();
    expect(local.reasoningEffort).toBe("none");
    expect(local.sharePlayerNames).toBe(true);

    // Modifica di una scheda.
    config = updateAi(config, "g2", { name: "Gemini 2.5 Pro" });
    expect(aiList(config).ais.find((a) => a.id === "g2")?.name).toBe("Gemini 2.5 Pro");

    // Rimuovendo la predefinita, lo diventa la prima rimasta.
    config = removeAi(config, "lm");
    expect(defaultAi(config)?.id).toBe("g1");
    config = removeAi(removeAi(config, "g1"), "g2");
    expect(defaultAi(config)).toBeNull();
});

test("l'analisi si ferma quando lo stesso errore si ripete", () => {
    const f = repeatedFailure(2);
    expect(f.fail("BadResponse")).toBe(false);
    expect(f.fail("BadResponse")).toBe(true);
    // Errori diversi o una spiegazione riuscita nel mezzo azzerano il conto.
    const g = repeatedFailure(2);
    expect(g.fail("BadResponse")).toBe(false);
    expect(g.fail("Server")).toBe(false);
    g.success();
    expect(g.fail("Server")).toBe(false);
    expect(g.fail("Server")).toBe(true);
});

test("interruttore del ragionamento", () => {
    // Spento per default (tranne Gemini): "none" e il margine del fornitore.
    const nemo = {
        ...newAi("custom", "Nemotron"),
        url: "https://openrouter.ai/api/v1",
        model: "m",
    };
    expect(aiSettings(nemo).reasoningEffort).toBe("none");
    expect(aiSettings(nemo).maxTokens).toBe(1000);
    expect(aiSettings(newAi("lmstudio", "LM Studio")).reasoningEffort).toBe("none");
    // Acceso: nessun valore imposto (ragiona come di default) e spazio per il ragionamento.
    const on = aiSettings({ ...nemo, reasoning: true });
    expect(on.reasoningEffort).toBeNull();
    expect(on.maxTokens).toBe(REASONING_MAX_TOKENS);
    // Gemini: acceso per default con ragionamento basso; si può spegnere.
    const gemini = { ...newAi("gemini", "Gemini"), apiKey: "k", model: "gemini-2.5-flash" };
    expect(aiSettings(gemini).reasoningEffort).toBe("low");
    expect(aiSettings({ ...gemini, reasoning: false }).reasoningEffort).toBe("none");
});

test("Gemini ragiona poco e ha margine per la risposta", () => {
    const s = aiSettings({ ...newAi("gemini", "Gemini"), apiKey: "k", model: "gemini-2.5-flash" });
    expect(s.reasoningEffort).toBe("low");
    expect(s.maxTokens).toBeGreaterThanOrEqual(4096);
});
