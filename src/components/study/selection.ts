// Selezione delle partite per la Diagnosi del piano di studi (fork).
// Le partite sono quelle dei database dell'utente (sezione Utente: account Lichess e Chess.com);
// qui si filtrano per database, cadenza e periodo e si stima il costo dell'analisi di Stockfish.
// Le funzioni di filtro e stima sono pure: si possono testare senza l'app.

import { atomWithStorage } from "jotai/utils";
import { commands } from "@/bindings";
import type { SuccessDatabaseInfo } from "@/utils/db";
import type { Session } from "@/utils/session";

// ---------------------------------------------------------------------------
// Cadenza
// ---------------------------------------------------------------------------

export type Speed = "bullet" | "blitz" | "rapid" | "classical" | "correspondence";

export const SPEEDS: Speed[] = ["bullet", "blitz", "rapid", "classical", "correspondence"];

/**
 * Cadenza dal tag TimeControl del PGN, con la regola di Lichess: tempo stimato = base + 40 ×
 * incremento (in secondi). Fino a 179 s bullet, fino a 479 blitz, fino a 1499 rapid, oltre
 * classica. Le partite per corrispondenza hanno "-" (Lichess) o "1/86400" (Chess.com, giorni).
 */
export function speedOf(timeControl: string | null | undefined): Speed | null {
    const tc = timeControl?.trim();
    if (!tc || tc === "?") return null;
    if (tc === "-" || tc.includes("/")) return "correspondence";
    const m = /^(\d+)(?:\+(\d+))?$/.exec(tc);
    if (!m) return null;
    const estimated = Number(m[1]) + 40 * Number(m[2] ?? 0);
    if (estimated <= 179) return "bullet";
    if (estimated <= 479) return "blitz";
    if (estimated <= 1499) return "rapid";
    return "classical";
}

// ---------------------------------------------------------------------------
// Partite e filtri
// ---------------------------------------------------------------------------

/** Dati di una partita che servono alla selezione (niente mosse). */
export type StudyGame = {
    /** Percorso del database. */
    db: string;
    id: number;
    /** "YYYY.MM.DD", se nota. */
    date: string | null;
    speed: Speed | null;
    plies: number;
};

export type StudyFilters = {
    /** Database esclusi (percorsi): così un database nuovo dell'utente entra da solo. */
    excludedDbs: string[];
    speeds: Speed[];
    period: "all" | "last" | "range";
    /** Numero di partite per "ultime N". */
    last: number;
    /** Intervallo di date "YYYY.MM.DD", estremi compresi; null = aperto. */
    from: string | null;
    to: string | null;
};

export const DEFAULT_FILTERS: StudyFilters = {
    excludedDbs: [],
    speeds: [...SPEEDS],
    period: "all",
    last: 100,
    from: null,
    to: null,
};

/** Impostazioni dell'analisi Stockfish in blocco (punto 2). */
export type RunSettings = {
    /** id del motore locale; vuoto = il primo disponibile. */
    engine: string;
    /** Processi Stockfish in parallelo, ognuno con 1 thread. */
    workers: number;
    fastDepth: number;
    deepDepth: number;
};

export const DEFAULT_RUN: RunSettings = { engine: "", workers: 4, fastDepth: 10, deepDepth: 18 };

export type StudySettings = {
    user: string;
    filters: StudyFilters;
    run?: RunSettings;
    /** Passo del piano di studi aperto: 0 Diagnosi, 1 Lezione, 2 Esercizio, 3 Verifica. */
    step?: number;
    /** Verifica: inizio dell'allenamento ("YYYY.MM.DD"); assente = metà delle partite. */
    verifyFrom?: string | null;
};

export const studySettingsAtom = atomWithStorage<StudySettings>("study-settings", {
    user: "",
    filters: DEFAULT_FILTERS,
    run: DEFAULT_RUN,
});

/** Impostazioni dell'analisi, anche se salvate da una versione precedente senza `run`. */
export function runSettings(settings: StudySettings): RunSettings {
    return { ...DEFAULT_RUN, ...settings.run };
}

function inRange(game: StudyGame, from: string | null, to: string | null) {
    if (!from && !to) return true;
    if (!game.date) return false;
    return (!from || game.date >= from) && (!to || game.date <= to);
}

/** Dalla più recente alla più vecchia (a parità di data, l'id più alto prima). */
function newestFirst(a: StudyGame, b: StudyGame) {
    return (b.date ?? "").localeCompare(a.date ?? "") || b.id - a.id;
}

/** Partite selezionate: database, cadenze e periodo ("ultime N" vale tra quelle già filtrate). */
export function selectGames(games: StudyGame[], f: StudyFilters): StudyGame[] {
    const base = games.filter(
        (g) =>
            !f.excludedDbs.includes(g.db) &&
            g.speed !== null &&
            f.speeds.includes(g.speed) &&
            (f.period !== "range" || inRange(g, f.from, f.to)),
    );
    if (f.period === "last") return base.sort(newestFirst).slice(0, Math.max(0, f.last));
    return base;
}

/** Partite per cadenza con gli altri filtri (database e intervallo di date), per i pulsanti. */
export function speedCounts(games: StudyGame[], f: StudyFilters): Record<Speed, number> {
    const counts = Object.fromEntries(SPEEDS.map((s) => [s, 0])) as Record<Speed, number>;
    for (const g of games) {
        if (f.excludedDbs.includes(g.db) || g.speed === null) continue;
        if (f.period === "range" && !inRange(g, f.from, f.to)) continue;
        counts[g.speed]++;
    }
    return counts;
}

// ---------------------------------------------------------------------------
// Stima del costo
// ---------------------------------------------------------------------------

/** Semimosse iniziali di solito da libro, che l'analisi salta. */
const BOOK_PLIES = 10;
/**
 * Secondi di motore per analisi (un processo), misurati su questo Mac con Stockfish 19 su 5
 * partite vere (profondità 10 e 18): 0,081 s. Dopo la prima analisi si usa il valore misurato
 * davvero (da study.db).
 */
export const DEFAULT_SECONDS_PER_ANALYSIS = 0.08;
/** Analisi per posizione: tutte nella passata veloce, circa il 20% anche in quella profonda. */
const ANALYSES_PER_POSITION = 1.2;

/** Data della partita più vecchia del gruppo ("YYYY.MM.DD"), se almeno una ha la data. */
export function oldestDate(games: StudyGame[]): string | null {
    let oldest: string | null = null;
    for (const g of games) if (g.date && (oldest === null || g.date < oldest)) oldest = g.date;
    return oldest;
}

/**
 * Posizioni da analizzare e tempo stimato con `workers` processi in parallelo.
 * `secondsPerAnalysis` è la velocità misurata, se c'è.
 */
export function estimate(
    games: StudyGame[],
    workers = 1,
    secondsPerAnalysis: number | null = null,
): { positions: number; seconds: number } {
    const positions = games.reduce((n, g) => n + Math.max(0, g.plies - BOOK_PLIES), 0);
    const perAnalysis = secondsPerAnalysis ?? DEFAULT_SECONDS_PER_ANALYSIS;
    const seconds = (positions * ANALYSES_PER_POSITION * perAnalysis) / Math.max(1, workers);
    return { positions, seconds: Math.round(seconds) };
}

/** Chiave di una partita: database e id. */
export function gameKey(db: string, id: number) {
    return `${db}#${id}`;
}

// ---------------------------------------------------------------------------
// Utenti e loro database (stessa logica della sezione Utente)
// ---------------------------------------------------------------------------

export type StudyAccount = { username: string; site: "lichess" | "chesscom" };
export type StudyUser = { name: string; accounts: StudyAccount[] };

/** Utenti della sezione Utente: un nome può raccogliere un account Lichess e uno Chess.com. */
export function studyUsers(sessions: Session[]): StudyUser[] {
    const users = new Map<string, StudyAccount[]>();
    for (const s of sessions) {
        const name = s.player || s.lichess?.username || s.chessCom?.username;
        if (!name) continue;
        const accounts = users.get(name) ?? [];
        if (s.lichess) accounts.push({ username: s.lichess.account.username, site: "lichess" });
        if (s.chessCom) accounts.push({ username: s.chessCom.username, site: "chesscom" });
        users.set(name, accounts);
    }
    return [...users].map(([name, accounts]) => ({ name, accounts }));
}

/**
 * Database di un account: il file scaricato dalla sezione Utente si chiama esattamente
 * `<username>_lichess.duckdb` o `<username>_chesscom.duckdb` (come in AccountCards). Il nome
 * esatto evita gli scambi tra username simili, per esempio "Luigik" e "Luigik28".
 */
export function userDatabases(
    user: StudyUser,
    dbs: SuccessDatabaseInfo[],
): { db: SuccessDatabaseInfo; username: string }[] {
    return dbs.flatMap((db) => {
        const account = user.accounts.find((a) =>
            [".duckdb", ".db3"].some((ext) => db.filename === `${a.username}_${a.site}${ext}`),
        );
        return account ? [{ db, username: account.username }] : [];
    });
}

/** Tutte le partite dell'utente nei suoi database (solo i dati per la selezione). */
export async function loadUserGames(
    sources: { db: SuccessDatabaseInfo; username: string }[],
): Promise<StudyGame[]> {
    const lists = await Promise.all(
        sources.map(async ({ db, username }) => {
            const res = await commands.getGames(db.file, {
                player1: username,
                sides: "Any",
                options: {
                    skipCount: true,
                    page: 1,
                    pageSize: Math.max(db.game_count, 1),
                    sort: "date",
                    direction: "desc",
                },
            });
            if (res.status === "error") throw new Error(res.error);
            return res.data.data.map((g): StudyGame => ({
                db: db.file,
                id: g.id,
                date: g.date ?? null,
                speed: speedOf(g.time_control),
                plies: g.ply_count ?? 0,
            }));
        }),
    );
    return lists.flat();
}
