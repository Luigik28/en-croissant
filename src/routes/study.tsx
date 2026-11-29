import { createFileRoute } from "@tanstack/react-router";
import StudyPage from "@/components/study/StudyPage";

// Fork (Coach): pagina del piano di studi personalizzato, all'indirizzo /study dell'app.
export const Route = createFileRoute("/study")({
  component: StudyPage,
});
