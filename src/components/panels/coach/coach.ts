// Logica del Coach (fork), separata dall'interfaccia.
// Flusso: analisi di Stockfish, la stessa del report (comando `analyzeGame` con le impostazioni
// del report; Rust ne conserva le linee nell'archivio delle analisi) → giudizio della mossa
// (annotazioni del report) → comando Rust `coachExplainMove` (fatti + prompt + LM Studio) →
// spiegazione salvata come commento della mossa nel PGN.
// Se la partita è già analizzata (report fatto prima) il Coach non rilancia Stockfish: prende le
// linee dall'archivio e analizza solo le posizioni che mancano.

import { isNormal } from "chessops";
import type { TFunction } from "i18next";
import { produce } from "immer";
import { atom, getDefaultStore } from "jotai";
import { atomFamily, atomWithStorage } from "jotai/utils";
import {
    type BestMoves,
    type CoachError,
    type CoachGameInfo,
    type CoachLine,
    type CoachMoveRequest,
    type CoachSettings,
    commands,
    type GoMode,
    type ScoreValue,
} from "@/bindings";
import { reportSettingsAtom } from "@/components/panels/analysis/ReportModal";
import type { TreeStore } from "@/state/store/tree";
import { type Annotation, isBasicAnnotation } from "@/utils/annotation";
import { getVariationLine } from "@/utils/chess";
import { positionFromFen } from "@/utils/chessops";
import type { Engine, LocalEngine } from "@/utils/engines";
import { getAnnotation } from "@/utils/score";
import type { Session } from "@/utils/session";
import { type GameHeaders, getNodeAtPath, type TreeNode } from "@/utils/treeReducer";
import { bookIndex, bumpArchiveVersion, lineFens, scoreCategory } from "./moveCategory";
import {
    isLocalUrl,
    PROVIDERS,
    type ProviderId,
    type ProviderSettings,
    REASONING_MAX_TOKENS,
} from "./providers";

// ---------------------------------------------------------------------------
// Impostazioni (salvate nel localStorage dell'app, chiavi API comprese). Motore e tempo di
// Stockfish sono quelli del report.
// ---------------------------------------------------------------------------

/** Un'AI configurata nella pagina "Intelligenza artificiale". Lo stesso fornitore può esserci più volte. */
export type AiEntry = {
    id: string;
    type: ProviderId;
    name: string;
    url: string;
    model: string;
    apiKey: string;
    /** Ragionamento del modello prima della risposta; assente = valore del fornitore. */
    reasoning?: boolean;
};

export type CoachConfig = {
    level: "beginner" | "advanced";
    /** AI aggiunte dall'utente. */
    ais?: AiEntry[];
    /** id dell'AI predefinita: quella che usa il Coach. */
    defaultAi?: string;
    /** Impostazioni delle versioni precedenti: convertite in `ais` alla lettura. */
    provider?: ProviderId;
    providers?: Partial<Record<ProviderId, ProviderSettings>>;
    url?: string;
    model?: string;
};

export const coachConfigAtom = atomWithStorage<CoachConfig>("coach-settings", {
    level: "beginner",
});

function newId(type: ProviderId) {
    return `${type}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`;
}

/** Nuova AI del fornitore indicato, con indirizzo e modello predefiniti. */
export function newAi(type: ProviderId, name: string): AiEntry {
    const preset = PROVIDERS[type];
    return { id: newId(type), type, name, url: preset.url, model: preset.model, apiKey: "" };
}

/**
 * Elenco delle AI e id della predefinita. Senza elenco salvato (versioni precedenti o primo
 * avvio) lo ricava dalle vecchie impostazioni: LM Studio sempre, più ogni fornitore configurato.
 */
export function aiList(config: CoachConfig): { ais: AiEntry[]; defaultId: string | null } {
    let ais = config.ais;
    let defaultId = config.defaultAi ?? null;
    if (!ais) {
        const lm = config.providers?.lmstudio;
        const lmPreset = PROVIDERS.lmstudio;
        ais = [
            {
                id: "lmstudio-1",
                type: "lmstudio",
                name: lmPreset.label,
                url: lm?.url || config.url || lmPreset.url,
                model: lm?.model ?? config.model ?? lmPreset.model,
                apiKey: lm?.apiKey ?? "",
            },
        ];
        for (const [type, saved] of Object.entries(config.providers ?? {}) as [
            ProviderId,
            ProviderSettings,
        ][]) {
            if (type === "lmstudio" || !(saved.apiKey || saved.model)) continue;
            const preset = PROVIDERS[type];
            ais.push({
                id: `${type}-1`,
                type,
                name: preset.label || type,
                url: saved.url || preset.url,
                model: saved.model,
                apiKey: saved.apiKey,
            });
        }
        defaultId = ais.find((a) => a.type === (config.provider ?? "lmstudio"))?.id ?? null;
    }
    if (!ais.some((a) => a.id === defaultId)) defaultId = ais[0]?.id ?? null;
    return { ais, defaultId };
}

/** L'AI usata dal Coach, se ce n'è almeno una. */
export function defaultAi(config: CoachConfig): AiEntry | null {
    const { ais, defaultId } = aiList(config);
    return ais.find((a) => a.id === defaultId) ?? null;
}

function withAis(config: CoachConfig, ais: AiEntry[], defaultId: string | null): CoachConfig {
    if (!ais.some((a) => a.id === defaultId)) defaultId = ais[0]?.id ?? null;
    return { ...config, ais, defaultAi: defaultId ?? undefined };
}

/** Aggiunge un'AI; se è la prima diventa la predefinita. */
export function addAi(config: CoachConfig, ai: AiEntry): CoachConfig {
    const { ais, defaultId } = aiList(config);
    return withAis(config, [...ais, ai], defaultId ?? ai.id);
}

export function updateAi(config: CoachConfig, id: string, patch: Partial<AiEntry>): CoachConfig {
    const { ais, defaultId } = aiList(config);
    return withAis(
        config,
        ais.map((a) => (a.id === id ? { ...a, ...patch, id } : a)),
        defaultId,
    );
}

/** Rimuove un'AI; se era la predefinita, lo diventa la prima rimasta. */
export function removeAi(config: CoachConfig, id: string): CoachConfig {
    const { ais, defaultId } = aiList(config);
    return withAis(
        config,
        ais.filter((a) => a.id !== id),
        defaultId,
    );
}

export function setDefaultAi(config: CoachConfig, id: string): CoachConfig {
    const { ais } = aiList(config);
    return withAis(config, ais, id);
}

/** Ragionamento acceso per questa AI (interruttore della pagina AI o valore del fornitore). */
export function reasoningOn(ai: AiEntry): boolean {
    return ai.reasoning ?? PROVIDERS[ai.type].reasoningDefault ?? false;
}

/** Impostazioni per il comando Rust di un'AI. */
export function aiSettings(ai: AiEntry): CoachSettings {
    const preset = PROVIDERS[ai.type];
    const reasoning = reasoningOn(ai);
    return {
        url: ai.url,
        model: ai.model,
        // temperature bassa: il modello deve attenersi ai fatti forniti.
        temperature: 0.3,
        // Ragionamento spento: "none" (Gemma in LM Studio, Nemotron su OpenRouter), più veloce.
        // Acceso: il valore del fornitore e spazio ampio, perché i token del ragionamento contano
        // nel limite e con poco spazio la risposta arriva tagliata o vuota.
        maxTokens: reasoning ? Math.max(preset.maxTokens, REASONING_MAX_TOKENS) : preset.maxTokens,
        apiKey: ai.apiKey.trim() || null,
        reasoningEffort: reasoning ? (preset.reasoningEffort ?? null) : "none",
        // I nomi dei giocatori restano sul computer: si inviano solo ai server locali. L'AI
        // integrata è allenata su prompt senza nomi: non li riceve, così i dati sono quelli
        // dell'allenamento.
        sharePlayerNames: isLocalUrl(ai.url) && ai.type !== "builtin",
    };
}

/** Impostazioni dell'AI predefinita (null se non ce n'è nessuna). */
export function llmSettings(config: CoachConfig): CoachSettings | null {
    const ai = defaultAi(config);
    return ai ? aiSettings(ai) : null;
}

/** Il motore scelto nelle impostazioni del report, o il primo motore locale. */
export function pickEngine(engines: Engine[] | undefined, id: string): LocalEngine | undefined {
    const local = (engines ?? []).filter((e): e is LocalEngine => e.type === "local");
    return local.find((e) => e.id === id) ?? local[0];
}

// ---------------------------------------------------------------------------
// Stato dell'analisi della partita intera, una per scheda (sopravvive al cambio di pannello)
// ---------------------------------------------------------------------------

export type KeyMove = {
    path: number[];
    label: string;
    annotation: Annotation | "";
    text?: string;
    error?: string;
};

export type CoachJob = {
    running: boolean;
    phase: "engine" | "explain" | "done" | "cancelled" | "error";
    done: number;
    total: number;
    keyMoves: KeyMove[];
    error?: string;
    coachError?: CoachError;
    /** Secondi di attesa per il limite di richieste del servizio cloud. */
    waitSeconds?: number;
    /** Da dove vengono le linee di Stockfish: report appena fatto o archivio delle analisi. */
    engineSource?: "report" | "archive";
};

export const coachJobFamily = atomFamily((_tab: string) => atom<CoachJob | null>(null));

// Richieste di annullamento, per scheda. Fuori da React: il ciclo continua anche se il pannello
// viene chiuso, e il bottone Annulla deve raggiungerlo anche dopo che il pannello è stato riaperto.
const cancelFlags = new Map<string, boolean>();

export function cancelJob(tab: string) {
    cancelFlags.set(tab, true);
    // Ferma sia il report avviato dal Coach sia le analisi delle singole posizioni.
    return Promise.all([
        commands.cancelAnalysis(`report_${tab}`),
        commands.cancelAnalysis(`coach_${tab}`),
    ]);
}

export function resetCancel(tab: string) {
    cancelFlags.set(tab, false);
}

export function isCancelled(tab: string) {
    return cancelFlags.get(tab) === true;
}

// ---------------------------------------------------------------------------
// Commento nel PGN: la spiegazione è una riga che inizia con "Coach: "
// ---------------------------------------------------------------------------

const COACH_PREFIX = "Coach: ";

export function getCoachText(comment: string | undefined): string | null {
    const line = (comment ?? "").split("\n").find((l) => l.startsWith(COACH_PREFIX));
    return line ? line.slice(COACH_PREFIX.length) : null;
}

/** Sostituisce (o aggiunge) la spiegazione del Coach lasciando intatto il resto del commento. */
function withCoachText(comment: string, text: string): string {
    const rest = comment
        .split("\n")
        .filter((l) => !l.startsWith(COACH_PREFIX))
        .join("\n")
        .trim();
    return rest ? `${rest}\n\n${COACH_PREFIX}${text}` : `${COACH_PREFIX}${text}`;
}

// ---------------------------------------------------------------------------
// Conversioni verso i tipi del comando Rust
// ---------------------------------------------------------------------------

function toLine(best: BestMoves): CoachLine {
    const v: ScoreValue = best.score.value;
    return {
        uciMoves: best.uciMoves,
        score: v.type === "mate" ? { cp: null, mate: v.value } : { cp: v.value, mate: null },
    };
}

/** Colore del giocatore che si allena: quello il cui nome coincide con un account collegato. */
export function userColor(headers: GameHeaders, sessions: Session[]): "white" | "black" | null {
    const names = sessions
        .flatMap((s) => [s.lichess?.username, s.chessCom?.username, s.player])
        .filter((n): n is string => !!n)
        .map((n) => n.toLowerCase());
    if (headers.white && names.includes(headers.white.toLowerCase())) return "white";
    if (headers.black && names.includes(headers.black.toLowerCase())) return "black";
    return null;
}

async function gameInfo(
    headers: GameHeaders,
    fens: string[],
    user: "white" | "black" | null,
): Promise<CoachGameInfo> {
    // Nome dell'apertura dal database di aperture dell'app (posizione più profonda riconosciuta).
    const opening = await commands.getOpeningFromFens(fens);
    return {
        white: headers.white || null,
        black: headers.black || null,
        whiteElo: headers.white_elo ?? null,
        blackElo: headers.black_elo ?? null,
        opening: opening.status === "ok" ? opening.data : null,
        eco: headers.eco ?? null,
        userColor: user,
    };
}

/** Messaggio leggibile per un errore del Coach; `t` è la funzione di traduzione. */
export function coachErrorMessage(e: CoachError, t: TFunction): string {
    switch (e.kind) {
        case "Unreachable":
            return isLocalUrl(e.detail)
                ? t("Coach.Error.Unreachable", { url: e.detail })
                : t("Coach.Error.UnreachableCloud", { url: e.detail });
        case "Timeout":
            return t("Coach.Error.Timeout");
        case "Server":
            return t("Coach.Error.Server", { detail: e.detail });
        case "BadResponse":
            return t("Coach.Error.BadResponse", { detail: e.detail });
        case "InvalidInput":
            return t("Coach.Error.InvalidInput", { detail: e.detail });
        case "NotInstalled":
            return e.detail ? t("Ai.Builtin.Unsupported") : t("Coach.Error.NotInstalled");
        case "Unauthorized":
            return t("Coach.Error.Unauthorized", { detail: e.detail });
        case "RateLimited":
            return e.detail
                ? t("Coach.Error.RateLimited", { seconds: e.detail })
                : t("Coach.Error.RateLimitedLater");
        default:
            return String(e);
    }
}

class CoachFailure extends Error {
    constructor(public coachError: CoachError) {
        super(coachError.kind);
    }
}

export function failureMessage(e: unknown, t: TFunction): string {
    if (e instanceof CoachFailure) return coachErrorMessage(e.coachError, t);
    return String(e);
}

// ---------------------------------------------------------------------------
// Stockfish e archivio delle analisi
// ---------------------------------------------------------------------------

type MoveAnalysis = { best: BestMoves[]; novelty: boolean; is_sacrifice: boolean };

/** Analisi di Stockfish, una per posizione; Rust la conserva anche nell'archivio. */
async function analyze(
    tab: string,
    engine: LocalEngine,
    goMode: GoMode,
    fen: string,
    moves: string[],
): Promise<MoveAnalysis[]> {
    const uciOptions = (engine.settings ?? []).map((s) => ({
        ...s,
        value: s.value?.toString() ?? "",
    }));
    const res = await commands.analyzeGame(
        `coach_${tab}`,
        engine.path,
        goMode,
        { annotateNovelties: false, fen, referenceDb: null, reversed: false, moves },
        uciOptions,
    );
    if (res.status === "error") throw new Error(String(res.error));
    bumpArchiveVersion();
    return res.data as MoveAnalysis[];
}

/** Analisi archiviate delle posizioni (null se una posizione non è mai stata analizzata). */
async function archived(fens: string[]): Promise<(MoveAnalysis | null)[]> {
    const rows = await commands.coachCachedAnalysis(fens);
    return rows.map((r) =>
        r
            ? {
                  best: JSON.parse(r.lines) as BestMoves[],
                  novelty: false,
                  is_sacrifice: r.isSacrifice,
              }
            : null,
    );
}

/** Posizione finita (matto o patta): Stockfish non la analizza. */
function isEnd(fen: string) {
    const [pos] = positionFromFen(fen);
    return pos?.isEnd() ?? false;
}

/** Nodi della linea principale, radice compresa. */
function mainline(root: TreeNode): TreeNode[] {
    const nodes = [root];
    while (nodes[nodes.length - 1].children.length > 0) {
        nodes.push(nodes[nodes.length - 1].children[0]);
    }
    return nodes;
}

/**
 * Serve il report prima delle spiegazioni? No se la partita ha già le valutazioni (report fatto,
 * anche in una sessione precedente) oppure se tutte le sue posizioni sono nell'archivio.
 */
export async function needsReport(store: TreeStore): Promise<boolean> {
    const open = mainline(store.getState().root).filter((n) => !isEnd(n.fen));
    if (open.every((n) => n.score)) return false;
    const cached = await archived(open.map((n) => n.fen));
    return cached.some((c) => !c);
}

/** Giudizio della mossa con le stesse soglie del report (?? ? ?! ! !! !?). */
function judge(
    prevprev: MoveAnalysis | null | undefined,
    before: MoveAnalysis,
    after: MoveAnalysis | null | undefined,
    node: TreeNode,
): Annotation | "" {
    if (!after || after.best.length === 0 || before.best.length === 0) return "";
    const color = node.halfMoves % 2 === 1 ? "white" : "black";
    return getAnnotation(
        prevprev?.best[0]?.score.value ?? null,
        before.best[0].score.value,
        after.best[0].score.value,
        color,
        before.best,
        after.is_sacrifice,
        node.san ?? "",
    );
}

// ---------------------------------------------------------------------------
// Spiegazione
// ---------------------------------------------------------------------------

export type ExplainContext = {
    store: TreeStore;
    config: CoachConfig;
    headers: GameHeaders;
    user: "white" | "black" | null;
    tab: string;
    engine: LocalEngine;
    goMode: GoMode;
};

/** FEN dalla radice fino al nodo indicato (compreso), per riconoscere l'apertura. */
function fensAlong(root: TreeNode, path: number[]): string[] {
    const fens = [root.fen];
    let node = root;
    for (const i of path) {
        node = node.children[i];
        if (!node) break;
        fens.push(node.fen);
    }
    return fens;
}

async function requestExplanation(
    ctx: ExplainContext,
    path: number[],
    moveUci: string,
    before: MoveAnalysis,
    after: MoveAnalysis | null | undefined,
    annotation: Annotation | "",
    book: boolean,
) {
    const root = ctx.store.getState().root;
    const node = getNodeAtPath(root, path);
    const parent = getNodeAtPath(root, path.slice(0, -1));
    const request: CoachMoveRequest = {
        fen: parent.fen,
        moveUci,
        bestLines: before.best.map(toLine),
        replyLine: after?.best[0] ? toLine(after.best[0]) : null,
        annotation,
        book,
        clockSeconds: node.clock ?? null,
        game: await gameInfo(ctx.headers, fensAlong(root, path), ctx.user),
        level: ctx.config.level,
    };
    const settings = llmSettings(ctx.config);
    if (!settings) throw new Error("nessuna AI configurata");
    const res = await commands.coachExplainMove(request, settings);
    if (res.status === "error") throw new CoachFailure(res.error);
    return res.data;
}

/** Scrive la spiegazione nel commento della mossa (e valutazione/simbolo se mancano). */
function saveExplanation(
    store: TreeStore,
    path: number[],
    text: string,
    after: MoveAnalysis | null | undefined,
    annotation: Annotation | "",
) {
    store.setState(
        produce((state) => {
            const node = getNodeAtPath(state.root, path);
            if (!node) return;
            node.comment = withCoachText(node.comment ?? "", text);
            if (!node.score && after?.best[0]) node.score = after.best[0].score;
            if (annotation && !node.annotations.some((a: Annotation) => isBasicAnnotation(a))) {
                node.annotations = [...node.annotations, annotation];
            }
            state.dirty = true;
        }),
    );
}

/** Giudizio già presente sulla mossa: annotazione del report (o messa a mano). */
function existingAnnotation(node: TreeNode): Annotation | undefined {
    return node.annotations.find((a) => isBasicAnnotation(a));
}

/** Spiega la mossa che porta al nodo `path`. Usa l'archivio, Stockfish solo se manca. */
export async function explainMove(ctx: ExplainContext, path: number[]) {
    const root = ctx.store.getState().root;
    const node = getNodeAtPath(root, path);
    const moves = getVariationLine(root, path);
    if (!node.move || moves.length === 0) throw new Error("no move");
    // Posizioni: (nonno,) genitore e nodo. Il nonno serve al giudizio "!" come nel report.
    const back = path.length >= 2 ? 2 : 1;
    const fens: string[] = [];
    for (let k = back; k >= 0; k--) {
        fens.push(getNodeAtPath(root, path.slice(0, path.length - k)).fen);
    }
    let analysis: (MoveAnalysis | null)[] = await archived(fens);
    const missing = analysis.some((a, k) => !a && !(k === fens.length - 1 && isEnd(node.fen)));
    if (missing) {
        analysis = await analyze(ctx.tab, ctx.engine, ctx.goMode, fens[0], moves.slice(-back));
    }
    const before = analysis[back - 1];
    const after = analysis[back];
    const prevprev = back === 2 ? analysis[0] : undefined;
    if (!before || before.best.length === 0) throw new Error("engine");
    // Le mosse da libro non ricevono un giudizio: sono teoria, il prompt lo dice a Gemma.
    const book = path.length <= (await bookIndex(lineFens(root, path)));
    const annotation = book
        ? ""
        : (existingAnnotation(node) ?? judge(prevprev, before, after, node));
    const result = await requestExplanation(
        ctx,
        path,
        moves[moves.length - 1],
        before,
        after,
        annotation,
        book,
    );
    saveExplanation(ctx.store, path, result.text, after, annotation);
    return { ...result, annotation };
}

/** Una cattura che riprende subito il pezzo appena catturato: "!" ovvio, non serve spiegarlo. */
function isRecapture(prev: TreeNode, node: TreeNode) {
    return (
        !!prev.move &&
        !!node.move &&
        isNormal(prev.move) &&
        isNormal(node.move) &&
        !!prev.san?.includes("x") &&
        !!node.san?.includes("x") &&
        prev.move.to === node.move.to
    );
}

const KEY_ANNOTATIONS: (Annotation | "")[] = ["??", "?", "?!", "!", "!!", "!?"];

/**
 * Errori consecutivi nell'analisi della partita: `fail` restituisce true quando lo stesso tipo di
 * errore si ripete `limit` volte di fila. Serve a fermarsi presto invece di consumare la quota
 * gratuita di un servizio cloud su un errore che si ripeterebbe a ogni mossa.
 */
export function repeatedFailure(limit = 2) {
    let last: string | null = null;
    let count = 0;
    return {
        fail(kind: string): boolean {
            count = kind === last ? count + 1 : 1;
            last = kind;
            return count >= limit;
        },
        success() {
            last = null;
            count = 0;
        },
    };
}

/** Attesa massima per il limite di richieste: oltre, è finita la quota (per esempio giornaliera). */
const MAX_WAIT_SECONDS = 120;

/**
 * Esegue `request`; se il servizio cloud risponde "troppe richieste" aspetta il tempo indicato
 * (conto alla rovescia in `onWait`) e riprova, al massimo 3 volte.
 */
async function withRateLimitRetry<T>(
    request: () => Promise<T>,
    onWait: (seconds: number | undefined) => void,
    cancelled: () => boolean,
): Promise<T> {
    for (let attempt = 0; ; attempt++) {
        try {
            return await request();
        } catch (e) {
            const limited = e instanceof CoachFailure && e.coachError.kind === "RateLimited";
            const wait = limited ? ((e.coachError.detail as number | null) ?? 20) : 0;
            if (!limited || wait > MAX_WAIT_SECONDS || attempt >= 3) throw e;
            for (let s = wait; s > 0; s--) {
                if (cancelled()) throw e;
                onWait(s);
                await new Promise((r) => setTimeout(r, 1000));
            }
            onWait(undefined);
        }
    }
}

/**
 * Spiega le mosse importanti della linea principale (errori, imprecisioni, mosse buone; non le
 * mosse da libro). Va chiamata quando la partita è già analizzata: dopo il report, oppure con
 * tutte le posizioni nell'archivio (vedi `needsReport`). Aggiorna `coachJobFamily(tab)` man mano.
 */
/** `afterReport`: il report è stato appena fatto (altrimenti le linee sono nell'archivio). */
export async function explainGame(ctx: ExplainContext, afterReport = false) {
    const jobAtom = coachJobFamily(ctx.tab);
    const setJob = (job: CoachJob) => getDefaultStore().set(jobAtom, job);
    const cancelled = () => isCancelled(ctx.tab);
    let job: CoachJob = {
        running: true,
        phase: "explain",
        done: 0,
        total: 0,
        keyMoves: [],
        engineSource: afterReport ? "report" : "archive",
    };
    setJob(job);

    let nodes = mainline(ctx.store.getState().root);
    const cached = await archived(nodes.map((n) => n.fen));

    // Analisi nell'archivio ma non nella partita (per esempio riaperta senza salvare): la si
    // applica come fa il report, così anche la scheda Report è completa. Senza Stockfish.
    const open = nodes.map((n, i) => ({ n, i })).filter(({ n }) => !isEnd(n.fen));
    if (open.some(({ n }) => !n.score) && open.every(({ i }) => cached[i])) {
        const { variations } = getDefaultStore().get(reportSettingsAtom);
        ctx.store.getState().addAnalysis(
            open.map(({ i }) => cached[i]!),
            { showVariations: variations },
        );
        nodes = mainline(ctx.store.getState().root);
    }

    // Mosse da spiegare, escluse quelle da libro (le prime `lastBook`). Il giudizio è quello del
    // report; per le partite con le sole valutazioni (per esempio da Lichess) si ricava da quelle.
    const mainPath: number[] = Array(nodes.length - 1).fill(0);
    const moves = getVariationLine(nodes[0], mainPath);
    const lastBook = await bookIndex(lineFens(nodes[0], mainPath));
    const keys: { index: number; annotation: Annotation | "" }[] = [];
    for (let i = lastBook + 1; i < nodes.length; i++) {
        const fromScores = scoreCategory(nodes[i - 1], nodes[i]);
        const annotation =
            existingAnnotation(nodes[i]) ??
            (fromScores === "?!" || fromScores === "?" || fromScores === "??" ? fromScores : "");
        if (!KEY_ANNOTATIONS.includes(annotation)) continue;
        if (annotation === "!" && isRecapture(nodes[i - 1], nodes[i])) continue;
        keys.push({ index: i, annotation });
    }
    const label = (i: number) => {
        const n = nodes[i];
        const num = Math.ceil(n.halfMoves / 2);
        return `${num}${n.halfMoves % 2 === 1 ? "." : "..."} ${n.san}`;
    };
    job = {
        ...job,
        total: keys.length,
        keyMoves: keys.map((k) => ({
            path: Array(k.index).fill(0),
            label: label(k.index),
            annotation: k.annotation,
        })),
    };
    setJob(job);

    const failures = repeatedFailure(2);
    for (let k = 0; k < keys.length; k++) {
        if (cancelled()) {
            setJob({ ...job, running: false, phase: "cancelled" });
            return;
        }
        const { index, annotation } = keys[k];
        const path = Array(index).fill(0);
        try {
            let before = cached[index - 1];
            let after = cached[index];
            // Linee mancanti nell'archivio (analisi fatta prima che esistesse): solo questa mossa.
            if (!before || (!after && !isEnd(nodes[index].fen))) {
                const res = await analyze(ctx.tab, ctx.engine, ctx.goMode, nodes[index - 1].fen, [
                    moves[index - 1],
                ]);
                before = res[0] ?? null;
                after = res[1] ?? null;
            }
            if (!before) throw new Error("engine");
            const result = await withRateLimitRetry(
                () =>
                    requestExplanation(
                        ctx,
                        path,
                        moves[index - 1],
                        before,
                        after,
                        annotation,
                        false,
                    ),
                (seconds) => {
                    job = { ...job, waitSeconds: seconds };
                    setJob(job);
                },
                cancelled,
            );
            saveExplanation(ctx.store, path, result.text, after, annotation);
            failures.success();
            job = {
                ...job,
                done: k + 1,
                keyMoves: job.keyMoves.map((m, j) => (j === k ? { ...m, text: result.text } : m)),
            };
            setJob(job);
        } catch (e) {
            if (cancelled()) {
                setJob({ ...job, running: false, phase: "cancelled" });
                return;
            }
            // Server spento, chiave non valida o quota finita: inutile continuare con le altre mosse.
            if (
                e instanceof CoachFailure &&
                ["Unreachable", "Timeout", "Unauthorized", "RateLimited"].includes(
                    e.coachError.kind,
                )
            ) {
                setJob({ ...job, running: false, phase: "error", coachError: e.coachError });
                return;
            }
            const failure = e instanceof CoachFailure ? e.coachError : null;
            job = {
                ...job,
                done: k + 1,
                keyMoves: job.keyMoves.map((m, j) =>
                    j === k
                        ? { ...m, error: e instanceof CoachFailure ? e.coachError.kind : String(e) }
                        : m,
                ),
            };
            setJob(job);
            // Stesso errore due volte di fila: inutile continuare con le altre mosse.
            if (failures.fail(failure?.kind ?? String(e))) {
                setJob({
                    ...job,
                    running: false,
                    phase: "error",
                    coachError: failure ?? undefined,
                    error: failure ? undefined : String(e),
                });
                return;
            }
        }
    }
    setJob({ ...job, running: false, phase: "done" });
}
