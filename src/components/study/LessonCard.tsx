import { Alert, Button, Group, Loader, Paper, Stack, Text, UnstyledButton } from "@mantine/core";
import {
  IconAlertCircle,
  IconBook,
  IconNotes,
  IconReload,
  IconSparkles,
} from "@tabler/icons-react";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { StudyExample } from "@/bindings";
import { dateLabel, moveLabel } from "./studyData";

// Lezione (fork): contenuto di un argomento. Numeri delle partite, testo della base di conoscenza,
// note personali, esempi (clic = partita aperta sulla mossa) e lezione dell'AI con il pulsante
// per generarla o rigenerarla.
export default function LessonCard({
  stats,
  knowledge,
  note,
  noteHint,
  examples,
  onOpenExample,
  explanation,
  busy,
  error,
  canExplain,
  onExplain,
  children,
}: {
  stats: string[];
  knowledge?: string | null;
  note?: string | null;
  /** Nome del file di nota suggerito, se non c'è ancora una nota. */
  noteHint?: string;
  examples: StudyExample[];
  onOpenExample: (e: StudyExample) => void;
  explanation?: string | null;
  busy: boolean;
  error?: string;
  canExplain: boolean;
  onExplain: () => void;
  children?: ReactNode;
}) {
  const { t } = useTranslation();
  return (
    <Stack gap={8}>
      {stats.map((s) => (
        <Text key={s} size="sm">
          {s}
        </Text>
      ))}
      {children}

      {knowledge && (
        <Paper withBorder p="sm">
          <Group gap={6} mb={4}>
            <IconBook size="1rem" />
            <Text size="sm" fw={600}>
              {t("Study.Lesson.Knowledge")}
            </Text>
          </Group>
          <Text size="sm">{knowledge}</Text>
        </Paper>
      )}
      {note ? (
        <Paper withBorder p="sm">
          <Group gap={6} mb={4}>
            <IconNotes size="1rem" />
            <Text size="sm" fw={600}>
              {t("Study.Lesson.Note")}
            </Text>
          </Group>
          <Text size="sm" style={{ whiteSpace: "pre-wrap" }}>
            {note}
          </Text>
        </Paper>
      ) : (
        noteHint && (
          <Text size="xs" c="dimmed">
            {t("Study.Lesson.NoteHint", { file: noteHint })}
          </Text>
        )
      )}

      {examples.length > 0 && (
        <Stack gap={2}>
          <Text size="sm" fw={600}>
            {t("Study.Lesson.Examples")}
          </Text>
          {examples.map((e) => (
            <UnstyledButton key={`${e.db}#${e.gameId}#${e.ply}`} onClick={() => onOpenExample(e)}>
              <Text size="sm" c="blue">
                {dateLabel(e.date)} · {e.opening ?? "?"} · {moveLabel(e.ply, e.san)}
                {e.bestSan ? ` (${t("Study.Report.Best")} ${e.bestSan})` : ""} · −
                {Math.round(e.loss)}
              </Text>
            </UnstyledButton>
          ))}
        </Stack>
      )}

      {explanation && (
        <Paper bg="var(--mantine-color-default-hover)" p="sm">
          <Text size="sm" style={{ whiteSpace: "pre-wrap" }}>
            {explanation}
          </Text>
        </Paper>
      )}
      {busy && (
        <Group gap="xs">
          <Loader size="xs" />
          <Text size="sm" c="dimmed">
            {t("Study.Lesson.Writing")}
          </Text>
        </Group>
      )}
      {error && (
        <Alert color="red" icon={<IconAlertCircle size="1rem" />}>
          {error}
        </Alert>
      )}
      <Group>
        <Button
          size="xs"
          variant={explanation ? "subtle" : "light"}
          leftSection={explanation ? <IconReload size="0.9rem" /> : <IconSparkles size="0.9rem" />}
          disabled={!canExplain}
          onClick={onExplain}
        >
          {explanation ? t("Study.Report.Regenerate") : t("Study.Lesson.Explain")}
        </Button>
      </Group>
    </Stack>
  );
}
