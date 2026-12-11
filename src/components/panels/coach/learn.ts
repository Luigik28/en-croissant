// «Impara dai tuoi errori» (fork), come su Lichess: dopo l'analisi della partita si torna alla
// posizione prima di ogni errore del giocatore e si cerca una mossa migliore.
// - Stockfish giudica le mosse provate (archivio delle analisi, altrimenti una breve analisi);
// - Rust (`coachLearnFacts`) spiega con fatti deterministici perché la mossa è sbagliata, senza
//   rivelare la soluzione, o perché è giusta, con le frecce da mostrare;
// - l'AI predefinita (`coachExplainAttempt`) aggiunge un paragrafo, se è accesa.
// Le mosse provate vanno su una copia dell'albero delle mosse: la partita non cambia mai.
// La classe non dipende da React: la usano sia la scheda Coach del desktop sia la sezione web.

import { atom, getDefaultStore } from "jotai";
import { atomFamily, atomWithStorage } from "jotai/utils";
import { makeFen, parseFen } from "chessops/fen";
import { makeUci } from "chessops";
import { produce } from "immer";
import {
    type BestMoves,
    type CoachError,
    type CoachLine,
    type CoachSettings,
    commands,
    type LearnAttempt,
    type LearnFacts,
    type ScoreValue,
} from "@/bindings";
import { createTreeStore, type TreeStore } from "@/state/store/tree";
import { isBasicAnnotation } from "@/utils/annotation";
import { positionFromFen } from "@/utils/chessops";
import type { LocalEngine } from "@/utils/engines";
import { getWinChance, normalizeScore } from "@/utils/score";
import { getNodeAtPath, type TreeNode } from "@/utils/treeReducer";
import { coachConfigAtom, llmSettings, toLine } from "./coach";
import {
    bookIndex,
    bumpArchiveVersion,
    lineFens,
    type MoveCategory,
    sameSan,
    scoreCategory,
} from "./moveCategory";

/** Profondità per giudicare una mossa provata: circa mezzo secondo sul Mac. */
const ATTEMPT_DEPTH = 18;
/** Profondità per la minaccia dell'avversario (posizione con il tratto a lui). */
const THREAT_DEPTH = 14;
/** Una minaccia conta se, con il tratto, l'avversario guadagna almeno tanti punti di probabilità. */
const THREAT_GAIN = 8;
/** Errori in posizioni già perse (sotto questa probabilità di vittoria) non si ripassano. */
const LOST_BELOW = 10;

type Color = "white" | "black";
export type MistakeAnnotation = "?!" | "?" | "??";

/** Paragrafo dell'AI acceso o spento (salvato nelle impostazioni dell'app). */
export const learnSettingsAtom = atomWithStorage("learn-settings", { ai: true });

export type LearnMistake = {
    /** Percorso del nodo dell'errore (linea principale). */
    path: number[];
    /** Posizione prima dell'errore: quella dell'esercizio. */
    fen: string;
    /** Posizione dopo l'errore. */
    afterFen: string;
    gameSan: string;
    gameUci: string;
    annotation: MistakeAnnotation;
    /** Per esempio "15. Bd3". */
    label: string;
    color: Color;
};

/**
 * - right: la mossa migliore o quasi (al massimo 2 punti di probabilità persi);
 * - good: buona ma non la migliore (fino a 5 punti), si riprova;
 * - wrong: imprecisione o errore;
 * - same: la mossa giocata nella partita.
 */
export type LearnOutcome = "right" | "good" | "wrong" | "same";

export type LearnAi = { loading: boolean; text?: string; error?: CoachError | string };

export type LearnFeedback = {
    san: string;
    outcome: LearnOutcome;
    category: MoveCategory;
    /** Valutazione dopo la mossa, dal lato del Bianco (null se la partita è finita). */
    score: ScoreValue | null;
    facts: LearnFacts | null;
    /** Mossa mostrata con "Mostra la soluzione". */
    solution: boolean;
    ai?: LearnAi;
};

export type LearnResult = "solved" | "helped" | "failed" | "skipped";

export type LearnPhase = "loading" | "solve" | "checking" | "feedback" | "done";

export type LearnThreat = { san: string; from: string; to: string };

export type LearnState = {
    mistakes: LearnMistake[];
    index: number;
    phase: LearnPhase;
    feedback: LearnFeedback | null;
    /** Aiuti chiesti per l'errore corrente: 1 la minaccia, 2 il pezzo da muovere. */
    hints: number;
    /** Minaccia dell'avversario: undefined finché non è calcolata, null se non ce n'è. */
    threat: LearnThreat | null | undefined;
    /** Pezzo da muovere (casa di partenza della mossa migliore), mostrato dal secondo aiuto. */
    hintSquare: string | null;
    tries: number;
    results: (LearnResult | null)[];
    error?: string;
};

export type LearnOptions = {
    engine: LocalEngine;
    /** Identificatore delle analisi (per esempio la scheda), per poterle fermare. */
    id: string;
    /** AI predefinita, letta al momento: null se non ce n'è o se il paragrafo è spento. */
    ai: () => CoachSettings | null;
    level: () => string;
};

// ---------------------------------------------------------------------------
// Errori della partita
// ---------------------------------------------------------------------------

function moverColor(node: TreeNode): Color {
    return node.halfMoves % 2 === 1 ? "white" : "black";
}

function winChance(score: ScoreValue, color: Color) {
    return getWinChance(normalizeScore(score, color));
}

/** Per esempio "15. Bd3" o "15... Bd3". */
export function moveLabel(node: TreeNode) {
    return `${Math.ceil(node.halfMoves / 2)}${node.halfMoves % 2 === 1 ? "." : "..."} ${node.san}`;
}

/**
 * Errori (?!, ?, ??) del colore indicato nella linea principale, in ordine di partita. Il
 * giudizio è quello del report; senza simboli si ricava dalle valutazioni. Escluse le mosse da
 * libro e le posizioni già perse prima dell'errore.
 */
export async function findMistakes(root: TreeNode, color: Color): Promise<LearnMistake[]> {
    const nodes = [root];
    while (nodes[nodes.length - 1].children.length > 0) {
        nodes.push(nodes[nodes.length - 1].children[0]);
    }
    if (nodes.length < 2) return [];
    const lastBook = await bookIndex(lineFens(root, Array(nodes.length - 1).fill(0)));
    const out: LearnMistake[] = [];
    for (let i = Math.max(1, lastBook + 1); i < nodes.length; i++) {
        const node = nodes[i];
        const parent = nodes[i - 1];
        if (!node.move || moverColor(node) !== color) continue;
        const annotation =
            node.annotations.find((a) => isBasicAnnotation(a)) ?? scoreCategory(parent, node);
        if (annotation !== "?!" && annotation !== "?" && annotation !== "??") continue;
        if (parent.score && winChance(parent.score.value, color) < LOST_BELOW) continue;
        out.push({
            path: Array(i).fill(0),
            fen: parent.fen,
            afterFen: node.fen,
            gameSan: node.san ?? "",
            gameUci: makeUci(node.move),
            annotation,
            label: moveLabel(node),
            color,
        });
    }
    return out;
}

// ---------------------------------------------------------------------------
// Stockfish
// ---------------------------------------------------------------------------

/** Analisi di una sola posizione con il comando del report (finisce anche nell'archivio). */
async function analyzeFen(
    engine: LocalEngine,
    id: string,
    fen: string,
    depth: number,
): Promise<BestMoves[]> {
    // Tabella hash piccola e una sola linea: il motore parte e risponde più in fretta.
    const uciOptions = (engine.settings ?? []).map((s) => ({
        name: s.name,
        value: s.name === "Hash" ? "64" : s.name === "MultiPV" ? "1" : (s.value?.toString() ?? ""),
    }));
    const res = await commands.analyzeGame(
        id,
        engine.path,
        { t: "Depth", c: depth },
        { fen, moves: [], annotateNovelties: false, referenceDb: null, reversed: false },
        uciOptions,
    );
    if (res.status === "error") throw new Error(String(res.error));
    bumpArchiveVersion();
    return res.data[0]?.best ?? [];
}

/** Linee dall'archivio delle analisi (quelle del report), altrimenti una breve analisi. */
async function linesFor(engine: LocalEngine, id: string, fen: string): Promise<BestMoves[]> {
    const [cached] = await commands.coachCachedAnalysis([fen]);
    if (cached) {
        const lines = JSON.parse(cached.lines) as BestMoves[];
        if (lines.length > 0) return lines;
    }
    return analyzeFen(engine, id, fen, ATTEMPT_DEPTH);
}

/** La stessa posizione con il tratto all'avversario (null se chi muove è sotto scacco). */
function nullMoveFen(fen: string): string | null {
    const [pos] = positionFromFen(fen);
    if (!pos || pos.isCheck()) return null;
    const setup = parseFen(fen);
    if (setup.isErr) return null;
    const s = setup.unwrap();
    // Dopo la "mossa passata" del Nero tocca al Bianco della mossa successiva.
    if (s.turn === "black") s.fullmoves += 1;
    s.turn = s.turn === "white" ? "black" : "white";
    s.epSquare = undefined;
    return makeFen(s);
}

function numbered(fen: string, san: string) {
    const parts = fen.split(" ");
    return `${parts[5] ?? "1"}${parts[1] === "w" ? "." : "..."} ${san}`;
}

function categoryFromLoss(loss: number): MoveCategory {
    if (loss > 20) return "??";
    if (loss > 10) return "?";
    if (loss > 5) return "?!";
    if (loss > 2) return "good";
    return "excellent";
}

// ---------------------------------------------------------------------------
// Sessione
// ---------------------------------------------------------------------------

export class LearnSession {
    /** Copia della partita su cui si provano le mosse: la scacchiera mostra questa. */
    readonly store: TreeStore;
    private state: LearnState;
    private listeners = new Set<() => void>();
    /** Cresce a ogni cambio di posizione: le risposte arrivate tardi si ignorano. */
    private seq = 0;
    private before: BestMoves[] = [];
    private gameReply: CoachLine | null = null;
    private threatUci: string | null = null;
    private aiCache = new Map<string, string>();

    constructor(
        private source: TreeStore,
        mistakes: LearnMistake[],
        private opts: LearnOptions,
    ) {
        const s = source.getState();
        this.store = createTreeStore(undefined, {
            root: s.root,
            headers: s.headers,
            position: [...s.position],
            dirty: false,
            report: s.report,
        });
        this.state = {
            mistakes,
            index: 0,
            phase: "loading",
            feedback: null,
            hints: 0,
            threat: undefined,
            hintSquare: null,
            tries: 0,
            results: mistakes.map(() => null),
        };
    }

    subscribe = (listener: () => void) => {
        this.listeners.add(listener);
        return () => {
            this.listeners.delete(listener);
        };
    };

    getState = () => this.state;

    private set(patch: Partial<LearnState>) {
        this.state = { ...this.state, ...patch };
        for (const l of this.listeners) l();
    }

    private get current(): LearnMistake | undefined {
        return this.state.mistakes[this.state.index];
    }

    private setResult(result: LearnResult) {
        const results = [...this.state.results];
        // Un errore risolto dopo aver visto la soluzione resta non risolto.
        if (results[this.state.index] === "failed" && result !== "failed") return;
        results[this.state.index] = result;
        this.set({ results });
    }

    /** Modifica un nodo della copia (simbolo, frecce, valutazione). */
    private editNode(path: number[], edit: (node: TreeNode) => void) {
        this.store.setState(
            produce((state) => {
                const node = getNodeAtPath(state.root, path);
                if (node) edit(node);
            }),
        );
    }

    /** Toglie le mosse provate: la posizione dell'errore torna com'era nella partita. */
    private cleanAttempts() {
        const m = this.current;
        if (!m) return;
        const parentPath = m.path.slice(0, -1);
        const original = getNodeAtPath(this.source.getState().root, parentPath);
        this.editNode(parentPath, (node) => {
            if (original) node.children = original.children;
            node.shapes = [];
        });
        this.store.getState().goToMove(parentPath);
    }

    start() {
        void this.goTo(0);
    }

    async goTo(index: number) {
        const seq = ++this.seq;
        // Prima si puliscono le prove dell'errore precedente, poi (dopo il cambio di indice)
        // si porta la scacchiera sul nuovo.
        this.cleanAttempts();
        const m = this.state.mistakes[index];
        if (!m) {
            this.set({ index, phase: "done", feedback: null });
            return;
        }
        this.set({
            index,
            phase: "loading",
            feedback: null,
            hints: 0,
            threat: undefined,
            hintSquare: null,
            tries: 0,
            error: undefined,
        });
        this.cleanAttempts();
        this.before = [];
        this.gameReply = null;
        this.threatUci = null;
        try {
            const before = await linesFor(this.opts.engine, `learn_${this.opts.id}`, m.fen);
            if (seq !== this.seq) return;
            this.before = before;
            this.set({ phase: "solve" });
        } catch (e) {
            if (seq !== this.seq) return;
            this.set({ phase: "solve", error: String(e) });
        }
        void this.loadExtras(seq, m);
    }

    /** In sottofondo: la linea dopo la mossa della partita e la minaccia dell'avversario. */
    private async loadExtras(seq: number, m: LearnMistake) {
        const id = `learn_bg_${this.opts.id}`;
        try {
            const [afterPos] = positionFromFen(m.afterFen);
            if (!afterPos?.isEnd()) {
                const lines = await linesFor(this.opts.engine, id, m.afterFen);
                if (seq !== this.seq) return;
                this.gameReply = lines[0] ? toLine(lines[0]) : null;
            }
            const nullFen = nullMoveFen(m.fen);
            const current = this.before[0]?.score.value;
            if (!nullFen || !current) {
                this.set({ threat: null });
                return;
            }
            const [threat] = await analyzeFen(this.opts.engine, id, nullFen, THREAT_DEPTH);
            if (seq !== this.seq) return;
            const opponent = m.color === "white" ? "black" : "white";
            const san = threat?.sanMoves[0];
            const gain = threat
                ? winChance(threat.score.value, opponent) - winChance(current, opponent)
                : 0;
            if (threat && san && (gain >= THREAT_GAIN || san.endsWith("#"))) {
                const uci = threat.uciMoves[0];
                this.threatUci = uci;
                this.set({
                    threat: {
                        san: numbered(nullFen, san),
                        from: uci.slice(0, 2),
                        to: uci.slice(2, 4),
                    },
                });
            } else {
                this.set({ threat: null });
            }
        } catch {
            if (seq === this.seq) this.set({ threat: null });
        }
    }

    /** Linea dopo la mossa della partita (la aspetta se è ancora in calcolo). */
    private async gameReplyLine(m: LearnMistake): Promise<CoachLine | null> {
        if (this.gameReply) return this.gameReply;
        const [afterPos] = positionFromFen(m.afterFen);
        if (afterPos?.isEnd()) return null;
        const lines = await linesFor(this.opts.engine, `learn_${this.opts.id}`, m.afterFen);
        this.gameReply = lines[0] ? toLine(lines[0]) : null;
        return this.gameReply;
    }

    /**
     * La mossa è già stata fatta sulla copia (la scacchiera la mostra): la si giudica. La
     * scacchiera del desktop la fa da sola; la pagina web la fa prima di chiamare questa.
     */
    async attempted() {
        if (this.state.phase !== "solve") return;
        await this.judge(false);
    }

    private async judge(solution: boolean) {
        const m = this.current;
        const st = this.store.getState();
        const node = st.currentNode();
        // La mossa deve partire dalla posizione dell'errore.
        const parent = m?.path.slice(0, -1).join(",");
        if (!m || !node.move || st.position.slice(0, -1).join(",") !== parent) return;
        if (st.position.length !== m.path.length) return;
        const seq = ++this.seq;
        this.set({ phase: "checking", feedback: null });
        try {
            const best = this.before[0];
            const [pos] = positionFromFen(node.fen);
            let category: MoveCategory;
            let outcome: LearnOutcome;
            let reply: CoachLine | null = null;
            let score: ScoreValue | null = null;
            if (sameSan(node.san, m.gameSan)) {
                outcome = "same";
                category = m.annotation;
                reply = await this.gameReplyLine(m);
                score = getNodeAtPath(st.root, m.path)?.score?.value ?? null;
            } else if (pos?.isCheckmate()) {
                outcome = "right";
                category = "best";
            } else if (best && sameSan(node.san, best.sanMoves[0])) {
                outcome = "right";
                category = "best";
                reply = { uciMoves: best.uciMoves.slice(1), score: toLine(best).score };
                score = best.score.value;
            } else {
                if (!best) throw new Error("engine");
                const [after] = pos?.isEnd()
                    ? []
                    : await analyzeFen(
                          this.opts.engine,
                          `learn_${this.opts.id}`,
                          node.fen,
                          ATTEMPT_DEPTH,
                      );
                if (seq !== this.seq) return;
                const afterScore: ScoreValue = after?.score.value ?? { type: "cp", value: 0 };
                const loss = Math.max(
                    0,
                    winChance(best.score.value, m.color) - winChance(afterScore, m.color),
                );
                category = categoryFromLoss(loss);
                outcome =
                    category === "excellent" ? "right" : category === "good" ? "good" : "wrong";
                reply = after ? toLine(after) : null;
                score = after?.score.value ?? null;
            }
            if (seq !== this.seq) return;

            const attempt: LearnAttempt = {
                fen: m.fen,
                moveUci: makeUci(node.move),
                category,
                bestLines: this.before.map(toLine),
                replyLine: reply,
                threatUci: this.threatUci,
                gameMoveUci: m.gameUci,
                gameReplyLine: await this.gameReplyLine(m).catch(() => null),
                gameAnnotation: m.annotation,
            };
            const res = await commands.coachLearnFacts(attempt);
            if (seq !== this.seq) return;
            const facts = res.status === "ok" ? res.data : null;

            // Sulla scacchiera: simbolo della mossa, frecce e valutazione.
            const path = st.position;
            this.editNode(path, (n) => {
                if (outcome === "wrong") n.annotations = [category as MistakeAnnotation];
                n.shapes = (facts?.shapes ?? []).map((s) => ({
                    orig: s.orig as never,
                    dest: (s.dest ?? undefined) as never,
                    brush: s.brush,
                }));
                if (score) n.score = { value: score, wdl: null };
            });

            if (outcome === "right") {
                this.setResult(
                    solution
                        ? "failed"
                        : this.state.tries === 0 && this.state.hints === 0
                          ? "solved"
                          : "helped",
                );
            }
            const feedback: LearnFeedback = {
                san: node.san ?? "",
                outcome,
                category,
                score,
                facts,
                solution,
            };
            this.set({
                phase: "feedback",
                feedback,
                tries: outcome === "right" ? this.state.tries : this.state.tries + 1,
            });
            if (outcome !== "good") void this.explain(seq, attempt);
        } catch (e) {
            if (seq !== this.seq) return;
            this.set({ phase: "solve", error: String(e) });
            this.store.getState().goToMove(m.path.slice(0, -1));
        }
    }

    /** Paragrafo dell'AI, se è accesa; resta in memoria per la sessione. */
    private async explain(seq: number, attempt: LearnAttempt) {
        const settings = this.opts.ai();
        if (!settings) return;
        const key = `${attempt.fen}|${attempt.moveUci}`;
        const patch = (ai: LearnAi) => {
            if (seq !== this.seq || !this.state.feedback) return;
            this.set({ feedback: { ...this.state.feedback, ai } });
        };
        const cached = this.aiCache.get(key);
        if (cached) {
            patch({ loading: false, text: cached });
            return;
        }
        patch({ loading: true });
        try {
            const res = await commands.coachExplainAttempt(attempt, this.opts.level(), settings);
            if (res.status === "error") {
                patch({ loading: false, error: res.error });
                return;
            }
            this.aiCache.set(key, res.data.text);
            patch({ loading: false, text: res.data.text });
        } catch (e) {
            patch({ loading: false, error: String(e) });
        }
    }

    /** Torna alla posizione dell'errore per un altro tentativo. */
    retry() {
        ++this.seq;
        this.cleanAttempts();
        this.showHints();
        this.set({ phase: "solve", feedback: null });
    }

    /** Frecce degli aiuti sulla posizione dell'errore. */
    private showHints() {
        const m = this.current;
        if (!m) return;
        const shapes: { orig: string; dest?: string; brush: string }[] = [];
        const { hints, threat, hintSquare } = this.state;
        if (hints >= 1 && threat) shapes.push({ orig: threat.from, dest: threat.to, brush: "red" });
        if (hints >= 2 && hintSquare) shapes.push({ orig: hintSquare, brush: "green" });
        this.editNode(m.path.slice(0, -1), (n) => {
            n.shapes = shapes.map((s) => ({
                orig: s.orig as never,
                dest: s.dest as never,
                brush: s.brush,
            }));
        });
    }

    /** Primo aiuto: la minaccia dell'avversario (se c'è); secondo: il pezzo da muovere. */
    hint() {
        if (this.state.phase !== "solve") return;
        const best = this.before[0]?.uciMoves[0];
        let hints = this.state.hints + 1;
        if (hints === 1 && !this.state.threat) hints = 2;
        this.set({ hints: Math.min(hints, 2), hintSquare: best ? best.slice(0, 2) : null });
        this.showHints();
    }

    /** Gioca la mossa migliore e la spiega. */
    async showSolution() {
        const m = this.current;
        const best = this.before[0];
        if (!m || !best?.sanMoves[0]) return;
        ++this.seq;
        this.cleanAttempts();
        this.setResult("failed");
        this.store.getState().makeMove({ payload: best.sanMoves[0], changeHeaders: false });
        await this.judge(true);
    }

    next() {
        void this.goTo(this.state.index + 1);
    }

    skip() {
        if (this.state.results[this.state.index] == null) this.setResult("skipped");
        this.next();
    }

    /** Ricomincia dagli errori non risolti al primo tentativo. */
    restart(onlyMissed: boolean) {
        const keep = this.state.mistakes.filter(
            (_, i) => !onlyMissed || this.state.results[i] !== "solved",
        );
        this.set({ mistakes: keep, results: keep.map(() => null), index: 0 });
        void this.goTo(0);
    }

    /** Ferma le analisi in corso (uscendo dall'esercizio). */
    stop() {
        ++this.seq;
        void commands.cancelAnalysis(`learn_${this.opts.id}`);
        void commands.cancelAnalysis(`learn_bg_${this.opts.id}`);
    }
}

// ---------------------------------------------------------------------------
// Desktop: una sessione per scheda
// ---------------------------------------------------------------------------

export const learnSessionFamily = atomFamily((_tab: string) => atom<LearnSession | null>(null));

/** Nuova sessione con l'AI predefinita (se il paragrafo dell'AI è acceso) e il livello del Coach. */
export function createLearnSession(
    store: TreeStore,
    mistakes: LearnMistake[],
    engine: LocalEngine,
    id: string,
): LearnSession {
    const jotai = getDefaultStore();
    return new LearnSession(store, mistakes, {
        engine,
        id,
        ai: () =>
            jotai.get(learnSettingsAtom).ai ? llmSettings(jotai.get(coachConfigAtom)) : null,
        level: () => jotai.get(coachConfigAtom).level,
    });
}
