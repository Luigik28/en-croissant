import { useNavigate } from "@tanstack/react-router";
import { resolve } from "@tauri-apps/api/path";
import { writeTextFile } from "@tauri-apps/plugin-fs";
import { INITIAL_FEN } from "chessops/fen";
import { useAtomValue, useSetAtom } from "jotai";
import { useTranslation } from "react-i18next";
import { commands } from "@/bindings";
import type { FileMetadata } from "@/components/files/file";
import {
    activeTabAtom,
    enginesAtom,
    gameInputColorAtom,
    gamePlayer1SettingsAtom,
    gamePlayer2SettingsAtom,
    puzzleThemeAtom,
    storedDocumentDirAtom,
    tabsAtom,
} from "@/state/atoms";
import { headersToPGN } from "@/utils/chess";
import type { LocalEngine } from "@/utils/engines";
import { openFile } from "@/utils/files";
import { createTab } from "@/utils/tabs";
import type { GameHeaders } from "@/utils/treeReducer";
import { studySettingsAtom } from "./selection";

// Piano di studi (fork): azioni comuni a Diagnosi, Lezione ed Esercizio. Aprono altre parti
// dell'app già esistenti: la scacchiera (partita sulla mossa), i Puzzle filtrati per tema, un
// repertorio in modalità pratica (ripetizione dilazionata) e una partita contro Stockfish.

/** Una mossa di una partita del database, da aprire sulla scacchiera. */
export type GameMove = { db: string; gameId: number; ply: number; date: string | null };

/** Forza minima di Stockfish con UCI_LimitStrength. */
const MIN_ELO = 1320;

/** Mosse SAN numerate dalla posizione iniziale: "1. e4 e5 2. Nf3". */
export function numberedMoves(sans: string[]) {
    return sans.map((s, i) => (i % 2 === 0 ? `${i / 2 + 1}. ${s}` : s)).join(" ");
}

/** Nome di file senza caratteri vietati. */
function safeName(name: string) {
    return name
        .replace(/[\\/:*?"<>|]+/g, " ")
        .replace(/\s+/g, " ")
        .trim();
}

export function useStudyActions(playerOf: Map<string, string>) {
    const { t } = useTranslation();
    const setTabs = useSetAtom(tabsAtom);
    const setActiveTab = useSetAtom(activeTabAtom);
    const setPuzzleTheme = useSetAtom(puzzleThemeAtom);
    const setInputColor = useSetAtom(gameInputColorAtom);
    const setPlayer1 = useSetAtom(gamePlayer1SettingsAtom);
    const setPlayer2 = useSetAtom(gamePlayer2SettingsAtom);
    const documentDir = useAtomValue(storedDocumentDirAtom);
    const engines = useAtomValue(enginesAtom);
    const settings = useAtomValue(studySettingsAtom);
    const navigate = useNavigate();

    /** Motore locale scelto per l'analisi in blocco (o il primo disponibile). */
    const localEngines = (engines ?? []).filter((e): e is LocalEngine => e.type === "local");
    const engine = localEngines.find((e) => e.id === settings.run?.engine) ?? localEngines[0];

    /** Apre la partita in una nuova scheda di analisi, alla posizione dopo `ply` semimosse. */
    async function openGame(m: GameMove) {
        const player = playerOf.get(m.db) ?? "";
        const res = await commands.getGames(m.db, {
            player1: player,
            sides: "Any",
            start_date: m.date ?? undefined,
            end_date: m.date ?? undefined,
            options: { skipCount: true, page: 1, pageSize: 10000, sort: "id", direction: "asc" },
        });
        if (res.status === "error") return;
        const game = res.data.data.find((g) => g.id === m.gameId);
        if (!game) return;
        await createTab({
            tab: { name: `${game.white} - ${game.black}`, type: "analysis" },
            setTabs,
            setActiveTab,
            pgn: game.moves,
            headers: game,
            gameOrigin: { kind: "database", database: m.db, gameId: game.id },
            position: Array(m.ply).fill(0),
        });
        navigate({ to: "/" });
    }

    /** Apre i Puzzle con il tema scelto (temi dei puzzle di Lichess). */
    async function openPuzzles(theme: string) {
        setPuzzleTheme(theme);
        await createTab({
            tab: { name: t("Home.PuzzleTraining"), type: "puzzles" },
            setTabs,
            setActiveTab,
        });
        navigate({ to: "/" });
    }

    /**
     * Crea (o aggiorna) un repertorio con la teoria dal punto di uscita e lo apre nella modalità
     * pratica. La pratica parte dal punto di uscita (intestazione Start); i progressi restano,
     * perché il mazzo dell'app si unisce per posizione.
     */
    async function openRepertoire(name: string, line: string[], color: "w" | "b") {
        const theory = await commands.studyTheory(line, color, 10);
        if (!theory || !documentDir) return false;
        const orientation = color === "w" ? "white" : "black";
        const headers: GameHeaders = {
            id: 0,
            fen: INITIAL_FEN,
            black: "",
            white: "",
            result: "*",
            event: name,
            site: "",
            orientation,
            start: Array(line.length).fill(0),
        };
        const pgn = `${headersToPGN(headers)}\n${theory.movetext} *\n`;
        const filename = safeName(`${t("Study.Exercise.RepertoireFile")} - ${name}`);
        const path = await resolve(documentDir, `${filename}.pgn`);
        const metadata = { type: "repertoire" as const, tags: [] };
        await writeTextFile(path, pgn);
        await writeTextFile(path.replace(/\.pgn$/, ".info"), JSON.stringify(metadata));
        const file: FileMetadata = {
            type: "file",
            name: filename,
            path,
            numGames: 1,
            metadata,
            lastModified: Date.now(),
        };
        await openFile(file, setTabs, setActiveTab);
        navigate({ to: "/" });
        return true;
    }

    /**
     * Sparring: partita contro Stockfish a forza ridotta (UCI_LimitStrength) dalla fine della
     * linea. Imposta i due giocatori della modalità Gioca (si possono cambiare prima di iniziare).
     */
    async function openSparring(
        name: string,
        line: string[],
        color: "w" | "b",
        elo: number | null,
    ) {
        if (engine) {
            const strength = Math.max(MIN_ELO, Math.round(elo ?? 1500));
            const base = (engine.settings ?? []).filter(
                (s) => !["UCI_LimitStrength", "UCI_Elo", "MultiPV"].includes(s.name),
            );
            setInputColor(color === "w" ? "white" : "black");
            setPlayer1({ type: "human", name: t("Study.Exercise.You") });
            setPlayer2({
                type: "engine",
                engine,
                go: { t: "Time", c: 1000 },
                engineSettings: [
                    ...base,
                    { name: "UCI_LimitStrength", value: true },
                    { name: "UCI_Elo", value: strength },
                ],
            });
        }
        const headers: GameHeaders = {
            id: 0,
            fen: INITIAL_FEN,
            black: "",
            white: "",
            result: "*",
            event: name,
            site: "",
            orientation: color === "w" ? "white" : "black",
            start: [],
        };
        const pgn = `${headersToPGN(headers)}\n${numberedMoves(line)} *\n`;
        await createTab({
            tab: { name, type: "play" },
            setTabs,
            setActiveTab,
            pgn,
            headers,
            position: line.map(() => 0),
        });
        navigate({ to: "/" });
    }

    return { openGame, openPuzzles, openRepertoire, openSparring, engine };
}
