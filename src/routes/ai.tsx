import { createFileRoute } from "@tanstack/react-router";
import { z } from "zod";
import AiPage from "@/components/ai/AiPage";

// Fork (Coach): pagina delle AI, all'indirizzo /ai dell'app. `selected` è l'id della scheda
// selezionata, come per la pagina dei motori.
const searchSchema = z.object({
  selected: z.string().optional(),
});

export const Route = createFileRoute("/ai")({
  component: AiPage,
  validateSearch: searchSchema,
});
