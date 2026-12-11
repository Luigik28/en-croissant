import {
  Alert,
  Badge,
  Button,
  CloseButton,
  Group,
  List,
  Loader,
  Paper,
  Progress,
  Stack,
  Switch,
  Text,
  UnstyledButton,
} from "@mantine/core";
import { IconBulb, IconCheck, IconPlayerSkipForward, IconX } from "@tabler/icons-react";
import { useAtom } from "jotai";
import { useSyncExternalStore } from "react";
import { useTranslation } from "react-i18next";
import { ANNOTATION_INFO } from "@/utils/annotation";
import { formatScore } from "@/utils/score";
import { coachErrorMessage } from "./coach";
import {
  type LearnFeedback,
  type LearnResult,
  type LearnSession,
  type LearnState,
  learnSettingsAtom,
} from "./learn";
import { categoryStyle } from "./moveCategory";

// «Impara dai tuoi errori» (fork): il pannello che guida l'esercizio. La scacchiera mostra la
// copia della partita della sessione; qui ci sono la mossa sbagliata nella partita, gli aiuti, il
// giudizio dei tentativi con i fatti e il paragrafo dell'AI, e alla fine il riepilogo.
// Lo usano la scheda Coach del desktop e la pagina della partita della sezione web.

const RESULT_COLOR: Record<LearnResult, string> = {
  solved: "green",
  helped: "yellow",
  failed: "red",
  skipped: "gray",
};

export function useLearnState(session: LearnSession): LearnState {
  return useSyncExternalStore(session.subscribe, session.getState);
}

export default function LearnPanel({
  session,
  onExit,
}: {
  session: LearnSession;
  onExit: () => void;
}) {
  const { t } = useTranslation();
  const state = useLearnState(session);
  const [settings, setSettings] = useAtom(learnSettingsAtom);
  const total = state.mistakes.length;
  const m = state.mistakes[state.index];
  const colorName = (c: "white" | "black") => t(c === "white" ? "Learn.White" : "Learn.Black");
  const done = state.phase === "done";

  return (
    <Paper withBorder p="sm">
      <Stack gap="xs">
        <Group justify="space-between" wrap="nowrap">
          <Text fw={600}>{t("Learn.Title")}</Text>
          <Group gap="xs" wrap="nowrap">
            {!done && (
              <Text size="sm" c="dimmed">
                {t("Learn.Progress", { n: state.index + 1, total })}
              </Text>
            )}
            <CloseButton aria-label={t("Learn.Exit")} onClick={onExit} />
          </Group>
        </Group>
        <Progress
          size="sm"
          value={total ? ((done ? total : state.index) / total) * 100 : 0}
          color="green"
        />

        {done || !m ? (
          <Summary session={session} state={state} onExit={onExit} />
        ) : (
          <>
            <Group gap="xs">
              <Text size="sm">{t("Learn.GameMove")}</Text>
              <Badge color={ANNOTATION_INFO[m.annotation].color} variant="filled" tt="none">
                {m.label}
                {m.annotation}
              </Badge>
            </Group>
            <Text size="sm" fw={500}>
              {t("Learn.Find", { color: colorName(m.color) })}
            </Text>
            {state.error && (
              <Alert color="red" p="xs">
                {t("Learn.Error", { error: state.error, interpolation: { escapeValue: false } })}
              </Alert>
            )}

            {state.phase === "loading" && <Waiting text={t("Learn.Loading")} />}
            {state.phase === "checking" && <Waiting text={t("Learn.Checking")} />}

            {state.phase === "solve" && (
              <>
                {state.hints >= 1 && (
                  <Text size="sm" c="dimmed">
                    {state.threat
                      ? t("Learn.Threat", {
                          color: colorName(m.color === "white" ? "black" : "white"),
                          move: state.threat.san,
                        })
                      : t("Learn.NoThreat")}
                  </Text>
                )}
                {state.hints >= 2 && (
                  <Text size="sm" c="dimmed">
                    {t("Learn.Piece")}
                  </Text>
                )}
                <Group gap="xs">
                  <Button
                    size="xs"
                    variant="light"
                    leftSection={<IconBulb size="0.9rem" />}
                    disabled={state.hints >= 2}
                    onClick={() => session.hint()}
                  >
                    {t("Learn.Hint")}
                  </Button>
                  <Button size="xs" variant="light" onClick={() => void session.showSolution()}>
                    {t("Learn.ShowSolution")}
                  </Button>
                  <Button
                    size="xs"
                    variant="subtle"
                    color="gray"
                    leftSection={<IconPlayerSkipForward size="0.9rem" />}
                    onClick={() => session.skip()}
                  >
                    {t("Learn.Skip")}
                  </Button>
                </Group>
              </>
            )}

            {state.phase === "feedback" && state.feedback && (
              <Feedback
                feedback={state.feedback}
                last={state.index === total - 1}
                onRetry={() => session.retry()}
                onSolution={() => void session.showSolution()}
                onNext={() => session.next()}
              />
            )}
          </>
        )}

        <Group justify="space-between" mt={4}>
          <Switch
            size="xs"
            label={t("Learn.AiSwitch")}
            checked={settings.ai}
            onChange={(e) => setSettings({ ...settings, ai: e.currentTarget.checked })}
          />
          <Text size="xs" c="dimmed">
            {t("Learn.Note")}
          </Text>
        </Group>
      </Stack>
    </Paper>
  );
}

function Waiting({ text }: { text: string }) {
  return (
    <Group gap="xs">
      <Loader size="xs" />
      <Text size="sm" c="dimmed">
        {text}
      </Text>
    </Group>
  );
}

function Feedback({
  feedback,
  last,
  onRetry,
  onSolution,
  onNext,
}: {
  feedback: LearnFeedback;
  last: boolean;
  onRetry: () => void;
  onSolution: () => void;
  onNext: () => void;
}) {
  const { t } = useTranslation();
  const { outcome, facts, ai } = feedback;
  const move = facts?.san ?? feedback.san;
  const style = categoryStyle(feedback.category);
  const raw = { interpolation: { escapeValue: false } };
  const title =
    outcome === "right"
      ? t(feedback.solution ? "Learn.Solution" : "Learn.Right", { move, ...raw })
      : outcome === "good"
        ? t("Learn.Good", { move, ...raw })
        : outcome === "same"
          ? t("Learn.Same", { move, ...raw })
          : t("Learn.Wrong", { move, ...raw });
  const color =
    outcome === "right"
      ? "green"
      : outcome === "good"
        ? "yellow"
        : outcome === "same"
          ? "orange"
          : "red";
  // Per una mossa "buona" i fatti ripetono solo il titolo.
  const reasons = outcome === "good" ? [] : (facts?.reasons ?? []);
  const hasArrows = outcome !== "right" && (facts?.shapes.length ?? 0) > 0;

  return (
    <Alert
      color={color}
      p="sm"
      icon={outcome === "right" ? <IconCheck size="1.1rem" /> : <IconX size="1.1rem" />}
      title={
        <Group gap="xs">
          <Text fw={600} size="sm">
            {title}
          </Text>
          <Badge size="sm" color={style.color} variant="light">
            {t(style.translationKey)}
          </Badge>
          {feedback.score && (
            <Text size="xs" c="dimmed" ff="monospace">
              {formatScore(feedback.score)}
            </Text>
          )}
        </Group>
      }
    >
      <Stack gap={6}>
        {reasons.length > 0 && (
          <List size="sm" spacing={2}>
            {reasons.map((r) => (
              <List.Item key={r}>{r}</List.Item>
            ))}
          </List>
        )}
        {facts?.line && (
          <Text size="sm">
            <Text span size="sm" c="dimmed">
              {t("Learn.Line")}{" "}
            </Text>
            {facts.line}
          </Text>
        )}
        {hasArrows && (
          <Text size="xs" c="dimmed">
            {t("Learn.Arrows")}
          </Text>
        )}
        {ai?.loading && <Waiting text={t("Learn.AiWriting")} />}
        {ai?.text && (
          <Text size="sm" style={{ whiteSpace: "pre-wrap" }}>
            {ai.text}
          </Text>
        )}
        {ai?.error && (
          <Text size="xs" c="red">
            {typeof ai.error === "string" ? ai.error : coachErrorMessage(ai.error, t)}
          </Text>
        )}
        <Group gap="xs" mt={4}>
          {outcome === "right" ? (
            <Button size="xs" color="green" onClick={onNext}>
              {last ? t("Learn.Finish") : t("Learn.Next")}
            </Button>
          ) : (
            <>
              <Button size="xs" onClick={onRetry}>
                {t("Learn.Retry")}
              </Button>
              <Button size="xs" variant="light" onClick={onSolution}>
                {t("Learn.ShowSolution")}
              </Button>
            </>
          )}
        </Group>
      </Stack>
    </Alert>
  );
}

function Summary({
  session,
  state,
  onExit,
}: {
  session: LearnSession;
  state: LearnState;
  onExit: () => void;
}) {
  const { t } = useTranslation();
  const solved = state.results.filter((r) => r === "solved").length;
  const missed = state.results.length - solved;
  return (
    <Stack gap="xs">
      <Text fw={500}>{t("Learn.Summary")}</Text>
      <Text size="sm">{t("Learn.Results", { solved, total: state.results.length })}</Text>
      <Group gap={6}>
        {state.mistakes.map((m, i) => {
          const r = state.results[i] ?? "skipped";
          return (
            <UnstyledButton key={m.label} onClick={() => void session.goTo(i)}>
              <Badge
                variant="light"
                color={RESULT_COLOR[r]}
                tt="none"
                style={{ cursor: "pointer" }}
              >
                {m.label}
                {m.annotation} · {t(`Learn.Result.${r}`)}
              </Badge>
            </UnstyledButton>
          );
        })}
      </Group>
      <Group gap="xs">
        {missed > 0 && (
          <Button size="xs" onClick={() => session.restart(true)}>
            {t("Learn.RedoMissed")}
          </Button>
        )}
        <Button size="xs" variant="light" onClick={() => session.restart(false)}>
          {t("Learn.RestartAll")}
        </Button>
        <Button size="xs" variant="subtle" color="gray" onClick={onExit}>
          {t("Learn.Exit")}
        </Button>
      </Group>
    </Stack>
  );
}
