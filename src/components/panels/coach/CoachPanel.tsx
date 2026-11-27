import { Badge, Button, Group, ScrollArea, Stack, Text } from "@mantine/core";
import { IconSparkles } from "@tabler/icons-react";
import { useContext } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { TreeStateContext } from "@/components/common/TreeStateContext";
import { ANNOTATION_INFO, isBasicAnnotation } from "@/utils/annotation";
import { formatScore } from "@/utils/score";
import { getNodeAtPath } from "@/utils/treeReducer";

// Scheda "Coach" (fork): per ora mostra i dati della mossa selezionata.
// Il bottone verrà collegato al comando Rust che chiama LM Studio (fase 2).
function CoachPanel() {
  const { t } = useTranslation();

  // Stessa lettura della mossa corrente usata dalla scheda Annota.
  const store = useContext(TreeStateContext)!;
  const root = useStore(store, (s) => s.root);
  const position = useStore(store, (s) => s.position);
  const node = getNodeAtPath(root, position);

  // Posizione iniziale: nessuna mossa da spiegare.
  if (!node.san) {
    return (
      <Text c="dimmed" p="md">
        {t("Coach.SelectMove")}
      </Text>
    );
  }

  // Stessa numerazione della notazione: halfMoves dispari = mossa del Bianco.
  const moveNumber = Math.ceil(node.halfMoves / 2);
  const isWhite = node.halfMoves % 2 === 1;
  // Solo i simboli di qualità della mossa (??, ?, ?!, !?, !, !!), come nel report.
  const annotations = node.annotations.filter((a) => isBasicAnnotation(a));

  return (
    <ScrollArea h="100%" offsetScrollbars>
      <Stack p="md" gap="sm">
        <Group justify="space-between" wrap="nowrap">
          <Text fw={600} size="lg">
            {moveNumber}
            {isWhite ? ". " : "... "}
            {node.san}
            {annotations.map((a) => (
              <Text span inherit c={ANNOTATION_INFO[a].color} key={a}>
                {a}
              </Text>
            ))}
          </Text>
          {node.score && <Badge variant="light">{formatScore(node.score.value)}</Badge>}
        </Group>

        <Text ff="monospace" size="xs" c="dimmed" style={{ wordBreak: "break-all" }}>
          {node.fen}
        </Text>

        <Button leftSection={<IconSparkles size="1rem" />} disabled>
          {t("Coach.ExplainMove")}
        </Button>
        <Text size="sm" c="dimmed">
          {t("Coach.NotConnected")}
        </Text>
      </Stack>
    </ScrollArea>
  );
}

export default CoachPanel;
