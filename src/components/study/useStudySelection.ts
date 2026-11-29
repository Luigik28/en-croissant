import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import useSWR from "swr";
import { commands, type StudyGameKey, type StudyGameRef } from "@/bindings";
import { getDatabases, type SuccessDatabaseInfo } from "@/utils/db";
import {
    type StudySettings,
    type StudyUser,
    gameKey,
    loadUserGames,
    runSettings,
    selectGames,
    speedCounts,
    userDatabases,
} from "./selection";

// Piano di studi (fork): partite dell'utente, filtri della Diagnosi e partite già analizzate e
// classificate. Sta nella pagina (non nella Diagnosi) perché Lezione ed Esercizio usano la stessa
// selezione e la Verifica tutte le partite analizzate; la classificazione automatica delle partite
// analizzate gira qualunque sia il passo.
export function useStudySelection(user: StudyUser | undefined, settings: StudySettings) {
    const filters = settings.filters;

    // Database dell'utente e sue partite. La chiave cambia con l'utente: si ricarica solo allora.
    const { data, error, isLoading } = useSWR(
        user ? ["study-games", user.name] : null,
        async () => {
            const dbs = (await getDatabases()).filter(
                (db): db is SuccessDatabaseInfo => db.type === "success",
            );
            const sources = userDatabases(user!, dbs);
            return { sources, games: await loadUserGames(sources) };
        },
    );

    // Partite già analizzate con le profondità scelte (study.db) e velocità misurata.
    const run = runSettings(settings);
    const dbFiles = useMemo(() => data?.sources.map((s) => s.db.file) ?? [], [data]);
    const { data: analyzed, mutate: refreshAnalyzed } = useSWR(
        dbFiles.length > 0
            ? ["study-analyzed", dbFiles.join("|"), run.fastDepth, run.deepDepth]
            : null,
        async () => {
            const res = await commands.studyAnalyzed(dbFiles, run.fastDepth, run.deepDepth);
            if (res.status === "error") throw new Error(res.error);
            return res.data;
        },
    );
    const analyzedKeys = useMemo(
        () => new Set((analyzed?.games ?? []).map((g) => gameKey(g.db, g.id))),
        [analyzed],
    );

    const games = useMemo(() => data?.games ?? [], [data]);
    const selected = useMemo(() => selectGames(games, filters), [games, filters]);
    // Verifica: tutte le partite con i database e le cadenze scelti, senza limiti di periodo.
    const filtered = useMemo(
        () => selectGames(games, { ...filters, period: "all" }),
        [games, filters],
    );
    const counts = useMemo(() => speedCounts(games, filters), [games, filters]);
    const toAnalyze = useMemo(
        () => selected.filter((g) => !analyzedKeys.has(gameKey(g.db, g.id))),
        [selected, analyzedKeys],
    );
    // Nome del giocatore in ogni database (per sapere quali mosse sono sue).
    const playerOf = useMemo(
        () => new Map((data?.sources ?? []).map((s) => [s.db.file, s.username])),
        [data],
    );
    const refs: StudyGameRef[] = useMemo(
        () =>
            toAnalyze.map((g) => ({
                db: g.db,
                id: g.id,
                player: playerOf.get(g.db) ?? "",
                plies: g.plies,
            })),
        [toAnalyze, playerOf],
    );

    // Partite analizzate ma non ancora classificate (o classificate con regole vecchie) si
    // classificano da sole, senza motore. Ognuna si prova una volta sola, così una partita che non
    // si può classificare non fa ripartire il ciclo.
    const classifiedKeys = useMemo(
        () => new Set((analyzed?.classified ?? []).map((g) => gameKey(g.db, g.id))),
        [analyzed],
    );
    const attempted = useRef(new Set<string>());
    const [classifying, setClassifying] = useState(false);
    useEffect(() => {
        if (classifying) return;
        const pending = filtered.filter((g) => {
            const key = gameKey(g.db, g.id);
            return analyzedKeys.has(key) && !classifiedKeys.has(key) && !attempted.current.has(key);
        });
        if (pending.length === 0) return;
        for (const g of pending) attempted.current.add(gameKey(g.db, g.id));
        setClassifying(true);
        commands
            .studyClassify(
                pending.map((g) => ({
                    db: g.db,
                    id: g.id,
                    player: playerOf.get(g.db) ?? "",
                    plies: g.plies,
                })),
            )
            .finally(() => {
                setClassifying(false);
                refreshAnalyzed();
            });
    }, [filtered, analyzedKeys, classifiedKeys, classifying, playerOf, refreshAnalyzed]);

    // Partite selezionate, analizzate e classificate: il dataset di Diagnosi, Lezione ed Esercizio.
    const datasetGames: StudyGameKey[] = useMemo(
        () =>
            selected
                .filter((g) => classifiedKeys.has(gameKey(g.db, g.id)))
                .map((g) => ({ db: g.db, id: g.id })),
        [selected, classifiedKeys],
    );
    // Verifica: partite analizzate e classificate di tutto il periodo, e partite nuove (più
    // recenti dell'ultima analizzata, cioè arrivate con un import) ancora da analizzare.
    const verifyGames: StudyGameKey[] = useMemo(
        () =>
            filtered
                .filter((g) => classifiedKeys.has(gameKey(g.db, g.id)))
                .map((g) => ({ db: g.db, id: g.id })),
        [filtered, classifiedKeys],
    );
    const latestAnalyzed = useMemo(
        () =>
            filtered
                .filter((g) => g.date && analyzedKeys.has(gameKey(g.db, g.id)))
                .reduce<string | null>((max, g) => (max && max >= g.date! ? max : g.date), null),
        [filtered, analyzedKeys],
    );
    const newGames: StudyGameRef[] = useMemo(
        () =>
            latestAnalyzed
                ? filtered
                      .filter(
                          (g) =>
                              g.date &&
                              g.date > latestAnalyzed &&
                              !analyzedKeys.has(gameKey(g.db, g.id)),
                      )
                      .map((g) => ({
                          db: g.db,
                          id: g.id,
                          player: playerOf.get(g.db) ?? "",
                          plies: g.plies,
                      }))
                : [],
        [filtered, latestAnalyzed, analyzedKeys, playerOf],
    );
    const onFinished = useCallback(() => {
        refreshAnalyzed();
    }, [refreshAnalyzed]);

    return {
        data,
        error,
        isLoading,
        analyzed,
        games,
        selected,
        counts,
        toAnalyze,
        playerOf,
        refs,
        classifying,
        datasetGames,
        verifyGames,
        latestAnalyzed,
        newGames,
        onFinished,
        run,
    };
}

export type StudySelection = ReturnType<typeof useStudySelection>;

/** Firma della selezione per le chiavi SWR. */
export function selectionSignature(games: StudyGameKey[]) {
    return games.map((g) => `${g.db}#${g.id}`).join("|");
}
