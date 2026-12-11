// Fork (sezione web): dati delle partite dell'utente, letti con i comandi dell'app attraverso il
// server (tauriShim.ts). Nessun accesso ai file: i database degli account hanno un nome fisso
// nella cartella dei database (come nella sezione Utente e nel piano di studi).
import { commands, type NormalizedGame, type StudyGameRef } from "@/bindings";
import {
    gameKey,
    loadUserGames,
    runSettings,
    type StudySettings,
    type StudyUser,
    selectGames,
} from "@/components/study/selection";
import type { SuccessDatabaseInfo } from "@/utils/db";
import type { Session } from "@/utils/session";

export type Site = "lichess" | "chesscom";

/** Un account dell'utente e il suo database (null se non è ancora stato scaricato). */
export type AccountSource = {
    site: Site;
    username: string;
    /** Token di Lichess, se l'account è collegato (download più veloce). */
    token: string | null;
    file: string;
    info: SuccessDatabaseInfo | null;
};

function join(dir: string, name: string) {
    return `${dir.replace(/[\\/]+$/, "")}/${name}`;
}

export async function accountSources(
    user: StudyUser,
    sessions: Session[],
    databasesDir: string,
): Promise<AccountSource[]> {
    return Promise.all(
        user.accounts.map(async (a): Promise<AccountSource> => {
            const file = join(databasesDir, `${a.username}_${a.site}.duckdb`);
            const token =
                a.site === "lichess"
                    ? (sessions.find((s) => s.lichess?.account.username === a.username)?.lichess
                          ?.accessToken ?? null)
                    : null;
            let info: SuccessDatabaseInfo | null = null;
            // Senza il controllo, aprire un database che non c'è lo creerebbe vuoto.
            const exists = await commands.fileExists(file);
            if (exists.status === "ok" && exists.data) {
                const res = await commands.getDbInfo(file);
                if (res.status === "ok" && !res.data.needs_conversion) {
                    info = { type: "success", ...res.data, file } as SuccessDatabaseInfo;
                }
            }
            return { site: a.site, username: a.username, token, file, info };
        }),
    );
}

/** Partite di un account, dalla più recente. */
export async function recentGames(
    source: AccountSource,
    page: number,
    pageSize: number,
): Promise<NormalizedGame[]> {
    const res = await commands.getGames(source.file, {
        player1: source.username,
        sides: "Any",
        options: { skipCount: true, page, pageSize, sort: "date", direction: "desc" },
    });
    if (res.status === "error") throw new Error(res.error);
    // Stessa data: la più tardi prima (il database ordina solo per giorno).
    return [...res.data.data].sort(
        (a, b) =>
            (b.date ?? "").localeCompare(a.date ?? "") ||
            (b.time ?? "").localeCompare(a.time ?? ""),
    );
}

export type NewGamesInfo = {
    /** Partite più recenti dell'ultima analizzata, da analizzare (come nella Verifica). */
    newGames: StudyGameRef[];
    /** Data dell'ultima partita analizzata (null se non ne è mai stata analizzata nessuna). */
    latestAnalyzed: string | null;
    /** Partite analizzate ma non ancora classificate per il piano di studi. */
    toClassify: StudyGameRef[];
};

/**
 * Partite nuove da analizzare in blocco: stessa regola della Verifica (`useStudySelection`), con
 * le cadenze e i database scelti nel piano di studi e senza limiti di periodo.
 */
export async function newGamesInfo(
    sources: AccountSource[],
    settings: StudySettings,
): Promise<NewGamesInfo> {
    const available = sources.filter((s) => s.info);
    if (available.length === 0) return { newGames: [], latestAnalyzed: null, toClassify: [] };
    const games = await loadUserGames(
        available.map((s) => ({ db: s.info!, username: s.username })),
    );
    const filtered = selectGames(games, { ...settings.filters, period: "all" });
    const run = runSettings(settings);
    const res = await commands.studyAnalyzed(
        available.map((s) => s.file),
        run.fastDepth,
        run.deepDepth,
    );
    if (res.status === "error") throw new Error(res.error);
    const analyzed = new Set(res.data.games.map((g) => gameKey(g.db, g.id)));
    const classified = new Set(res.data.classified.map((g) => gameKey(g.db, g.id)));
    const playerOf = new Map(available.map((s) => [s.file, s.username]));
    const ref = (g: (typeof filtered)[number]): StudyGameRef => ({
        db: g.db,
        id: g.id,
        player: playerOf.get(g.db) ?? "",
        plies: g.plies,
    });
    const latestAnalyzed = filtered
        .filter((g) => g.date && analyzed.has(gameKey(g.db, g.id)))
        .reduce<string | null>((max, g) => (max && max >= g.date! ? max : g.date), null);
    const newGames = latestAnalyzed
        ? filtered
              .filter(
                  (g) => g.date && g.date > latestAnalyzed && !analyzed.has(gameKey(g.db, g.id)),
              )
              .map(ref)
        : [];
    const toClassify = filtered
        .filter((g) => analyzed.has(gameKey(g.db, g.id)) && !classified.has(gameKey(g.db, g.id)))
        .map(ref);
    return { newGames, latestAnalyzed, toClassify };
}

/** Risultato della partita per l'utente: "win", "draw", "loss" o null se non finita. */
export function userResult(game: NormalizedGame, username: string): "win" | "draw" | "loss" | null {
    const white = game.white.toLowerCase() === username.toLowerCase();
    if (game.result === "1/2-1/2") return "draw";
    if (game.result === "1-0") return white ? "win" : "loss";
    if (game.result === "0-1") return white ? "loss" : "win";
    return null;
}
