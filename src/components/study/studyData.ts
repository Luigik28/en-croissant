import { join } from "@tauri-apps/api/path";
import { useAtomValue } from "jotai";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import useSWR from "swr";
import { type CoachError, commands, type StudyExplanation, type StudyGameKey } from "@/bindings";
import { coachErrorMessage } from "@/components/panels/coach/coach";
import { storedDocumentDirAtom } from "@/state/atoms";
import { selectionSignature } from "./useStudySelection";

// Piano di studi (fork): dati comuni a Diagnosi, Lezione ed Esercizio, letti dal backend con SWR.
// Le chiavi dipendono dalle partite selezionate: le pagine che usano la stessa chiave condividono
// la cache, così passare da un passo all'altro non ricalcola niente.

/** Cartella delle note personali (dentro la cartella dei documenti dell'app). */
export function useNotesDir() {
    const documentDir = useAtomValue(storedDocumentDirAtom);
    const { data } = useSWR(documentDir ? ["study-notes-dir", documentDir] : null, () =>
        join(documentDir, "Piano di studi", "note"),
    );
    return data ?? null;
}

/** Rapporto di diagnosi (punti deboli), con spiegazioni e lezioni dell'AI già salvate. */
export function useStudyReport(games: StudyGameKey[]) {
    return useSWR(
        games.length > 0 ? ["study-report", selectionSignature(games)] : null,
        async () => {
            const res = await commands.studyReport(games);
            if (res.status === "error") throw new Error(res.error);
            return res.data;
        },
    );
}

/** Lezione: gruppi per struttura, squilibrio e finale, aperture per colore. */
export function useStudyLesson(games: StudyGameKey[]) {
    const notesDir = useNotesDir();
    const swr = useSWR(
        games.length > 0 && notesDir ? ["study-lesson", selectionSignature(games), notesDir] : null,
        async () => {
            const res = await commands.studyLesson(games, notesDir);
            if (res.status === "error") throw new Error(res.error);
            return res.data;
        },
    );
    return { ...swr, notesDir };
}

/** Esercizi dalle posizioni prima degli errori, con lo stato della ripetizione. */
export function useStudyExercises(games: StudyGameKey[]) {
    return useSWR(
        games.length > 0 ? ["study-exercises", selectionSignature(games)] : null,
        async () => {
            const res = await commands.studyExercises(games);
            if (res.status === "error") throw new Error(res.error);
            return res.data;
        },
    );
}

/** Verifica: periodi prima e dopo `from` ("YYYY.MM.DD", null = metà delle partite). */
export function useStudyVerify(games: StudyGameKey[], from: string | null) {
    return useSWR(
        games.length > 0 ? ["study-verify", selectionSignature(games), from ?? ""] : null,
        async () => {
            const res = await commands.studyVerify(games, from);
            if (res.status === "error") throw new Error(res.error);
            return res.data;
        },
    );
}

/**
 * Chiamate all'AI una per volta, con l'argomento in corso e gli errori per argomento.
 * `run` restituisce false se la chiamata fallisce (per fermare "spiega tutti").
 */
export function useAiCalls() {
    const { t } = useTranslation();
    const [busy, setBusy] = useState<string | null>(null);
    const [errors, setErrors] = useState<Record<string, string>>({});
    async function run(
        key: string,
        call: () => Promise<
            { status: "ok"; data: StudyExplanation } | { status: "error"; error: CoachError }
        >,
        done: () => Promise<unknown>,
    ) {
        setBusy(key);
        setErrors((e) => ({ ...e, [key]: "" }));
        const res = await call();
        setBusy(null);
        if (res.status === "error") {
            setErrors((e) => ({ ...e, [key]: coachErrorMessage(res.error, t) }));
            return false;
        }
        await done();
        return true;
    }
    return { busy, errors, run };
}

export function pct(n: number, d: number) {
    return d > 0 ? Math.round((100 * n) / d) : 0;
}

/** "12. Nf3" o "12... Nf6" dal numero di semimossa. */
export function moveLabel(ply: number, san: string) {
    const n = Math.ceil(ply / 2);
    return ply % 2 === 1 ? `${n}. ${san}` : `${n}... ${san}`;
}

/** Linea numerata da una semimossa: "12... Nc7+ 13. Kf1 Nxa8". */
export function lineLabel(ply: number, sans: string[]) {
    return sans
        .map((san, i) => {
            const p = ply + i;
            return i === 0 || p % 2 === 1 ? moveLabel(p, san) : san;
        })
        .join(" ");
}

/** "YYYY.MM.DD" → "DD/MM/YYYY". */
export function dateLabel(date: string | null) {
    if (!date) return "";
    const [y, m, d] = date.split(".");
    return `${d}/${m}/${y}`;
}
