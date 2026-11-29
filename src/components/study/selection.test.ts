import { expect, test } from "vitest";
import type { Session } from "@/utils/session";
import {
    DEFAULT_FILTERS,
    estimate,
    oldestDate,
    type StudyFilters,
    type StudyGame,
    selectGames,
    speedCounts,
    speedOf,
    studyUsers,
    userDatabases,
} from "./selection";

test("cadenza dal TimeControl come Lichess (base + 40 × incremento)", () => {
    expect(speedOf("120+1")).toBe("bullet"); // 160 s
    expect(speedOf("60")).toBe("bullet");
    expect(speedOf("180")).toBe("blitz"); // 180 s
    expect(speedOf("300")).toBe("blitz");
    expect(speedOf("180+2")).toBe("blitz"); // 260 s
    expect(speedOf("600")).toBe("rapid");
    expect(speedOf("900+10")).toBe("rapid"); // 1300 s
    expect(speedOf("1800")).toBe("classical");
    expect(speedOf("-")).toBe("correspondence"); // Lichess
    expect(speedOf("1/86400")).toBe("correspondence"); // Chess.com, 1 giorno a mossa
    expect(speedOf("?")).toBeNull();
    expect(speedOf("")).toBeNull();
    expect(speedOf(null)).toBeNull();
});

const g = (
    id: number,
    db: string,
    date: string | null,
    speed: StudyGame["speed"],
    plies = 60,
): StudyGame => ({
    id,
    db,
    date,
    speed,
    plies,
});

const games: StudyGame[] = [
    g(1, "cc", "2026.11.01", "bullet"),
    g(2, "cc", "2026.11.05", "blitz"),
    g(3, "cc", "2026.11.10", "rapid"),
    g(4, "cc", "2026.11.20", "blitz"),
    g(5, "li", "2026.11.25", "blitz"),
    g(6, "li", null, "rapid"),
    g(7, "cc", "2026.11.26", null), // cadenza sconosciuta: mai selezionata
];

test("filtri: database, cadenze e periodo", () => {
    const all = selectGames(games, DEFAULT_FILTERS);
    expect(all.map((x) => x.id).sort()).toEqual([1, 2, 3, 4, 5, 6]);

    const blitzCc: StudyFilters = { ...DEFAULT_FILTERS, speeds: ["blitz"], excludedDbs: ["li"] };
    expect(
        selectGames(games, blitzCc)
            .map((x) => x.id)
            .sort(),
    ).toEqual([2, 4]);

    // Intervallo di date, estremi compresi; le partite senza data restano fuori.
    const range: StudyFilters = {
        ...DEFAULT_FILTERS,
        period: "range",
        from: "2026.11.05",
        to: "2026.11.20",
    };
    expect(
        selectGames(games, range)
            .map((x) => x.id)
            .sort(),
    ).toEqual([2, 3, 4]);
    const openEnd: StudyFilters = { ...range, to: null };
    expect(
        selectGames(games, openEnd)
            .map((x) => x.id)
            .sort(),
    ).toEqual([2, 3, 4, 5]);

    // Ultime N tra quelle già filtrate, dalla più recente.
    const last2: StudyFilters = { ...DEFAULT_FILTERS, period: "last", last: 2, speeds: ["blitz"] };
    expect(selectGames(games, last2).map((x) => x.id)).toEqual([5, 4]);
});

test("conteggi per cadenza: rispettano database e date, non le cadenze scelte", () => {
    const f: StudyFilters = { ...DEFAULT_FILTERS, speeds: ["bullet"], excludedDbs: ["li"] };
    expect(speedCounts(games, f)).toEqual({
        bullet: 1,
        blitz: 2,
        rapid: 1,
        classical: 0,
        correspondence: 0,
    });
});

test("stima: semimosse senza il libro, processi e velocità misurata", () => {
    const games2 = [g(1, "a", null, "blitz", 60), g(2, "a", null, "blitz", 6)];
    const one = estimate(games2);
    expect(one.positions).toBe(50); // 60 - 10, e la partita corta non conta
    expect(one.seconds).toBeGreaterThan(0);
    // Con 4 processi circa un quarto del tempo.
    expect(estimate(games2, 4).seconds).toBe(Math.round(one.seconds / 4));
    // Velocità misurata: 50 posizioni × 1,2 analisi × 0,2 s = 12 s.
    expect(estimate(games2, 1, 0.2).seconds).toBe(12);
});

test("utenti della sezione Utente: un nome con account Lichess e Chess.com", () => {
    const sessions = [
        { player: "Luigi", chessCom: { username: "Luigik28", stats: [] }, updatedAt: 0 },
        {
            player: "Luigi",
            lichess: { username: "luigik", account: { username: "Luigik" } },
            updatedAt: 0,
        },
        { chessCom: { username: "Altro", stats: [] }, updatedAt: 0 },
    ] as unknown as Session[];
    expect(studyUsers(sessions)).toEqual([
        {
            name: "Luigi",
            accounts: [
                { username: "Luigik28", site: "chesscom" },
                { username: "Luigik", site: "lichess" },
            ],
        },
        { name: "Altro", accounts: [{ username: "Altro", site: "chesscom" }] },
    ]);
});

test("database dell'utente: nome di file esatto, senza scambi tra username simili", () => {
    const user = {
        name: "Luigi",
        accounts: [
            { username: "Luigik", site: "lichess" as const },
            { username: "Luigik28", site: "chesscom" as const },
        ],
    };
    const db = (filename: string) => ({ filename, file: `/db/${filename}` }) as never;
    const found = userDatabases(user, [
        db("Luigik28_chesscom.duckdb"),
        db("Luigik_lichess.duckdb"),
        db("Altro_chesscom.duckdb"),
    ]);
    expect(found.map((f) => [f.username, (f.db as { filename: string }).filename])).toEqual([
        ["Luigik28", "Luigik28_chesscom.duckdb"],
        ["Luigik", "Luigik_lichess.duckdb"],
    ]);
});

test("data della partita più vecchia tra le selezionate", () => {
    const last3: StudyFilters = { ...DEFAULT_FILTERS, period: "last", last: 3 };
    // Ultime 3: 5 (25/11), 4 (20/11), 3 (10/11); la 6 non ha data e resta in fondo.
    expect(oldestDate(selectGames(games, last3))).toBe("2026.11.10");
    expect(oldestDate([g(1, "a", null, "blitz")])).toBeNull();
    expect(oldestDate([])).toBeNull();
});
