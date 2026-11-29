import type { TFunction } from "i18next";
import type { StudyAspect } from "@/bindings";
import { pct } from "./studyData";

// Piano di studi (fork): titolo e numeri principali di un aspetto della diagnosi, in testo.
// Usati da Diagnosi, Lezione, Esercizio e Verifica.

/** Titolo di un aspetto. */
export function aspectTitle(a: Pick<StudyAspect, "family" | "arg">, t: TFunction): string {
    const arg = a.arg ?? "";
    switch (a.family) {
        case "missed":
        case "allowed":
            return t(`Study.Aspect.${a.family}`, {
                theme: t(`Study.Theme.${arg}`, { defaultValue: arg }),
            });
        case "phase":
            return t("Study.Aspect.phase", { phase: t(`Study.Phase.${arg}`) });
        case "endgame":
            return t(`Study.Endgame.${arg}`, { defaultValue: arg });
        case "opening":
            return t("Study.Aspect.opening", { name: arg });
        default:
            return t(`Study.Aspect.${a.family}`);
    }
}

/** Numeri principali di un aspetto, in una riga. */
export function aspectStats(a: StudyAspect, t: TFunction): string {
    switch (a.family) {
        case "missed":
            return t("Study.Stats.missed", {
                occ: a.occasions,
                err: a.errors,
                pct: pct(a.errors, a.occasions),
            });
        case "allowed":
            return t("Study.Stats.allowed", {
                err: a.errors,
                every: Math.round(a.occasions / Math.max(1, a.errors)),
            });
        case "unpunished":
            return t("Study.Stats.unpunished", {
                occ: a.occasions,
                err: a.errors,
                pct: pct(a.errors, a.occasions),
            });
        default: {
            let s = t("Study.Stats.situational", {
                occ: a.occasions,
                err: a.errors,
                pct: pct(a.errors, a.occasions),
            });
            if (a.baseline != null) {
                s += t("Study.Stats.baseline", { pct: Math.round(a.baseline * 100) });
            }
            return s;
        }
    }
}
