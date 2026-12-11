// Fork (sezione web): schermata iniziale. Per l'utente scelto (sezione Utente dell'app):
// - aggiornamento dei database dei suoi account Lichess e Chess.com;
// - analisi in blocco delle partite nuove (come nella Verifica del piano di studi);
// - elenco delle partite, dalla più recente; un tocco apre la partita.
import {
  Alert,
  Badge,
  Button,
  Card,
  Container,
  Group,
  Loader,
  Progress,
  SegmentedControl,
  Select,
  Stack,
  Text,
  Title,
  UnstyledButton,
} from "@mantine/core";
import { IconDownload, IconPlayerPause, IconPlayerPlay, IconX } from "@tabler/icons-react";
import { useAtomValue } from "jotai";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type NormalizedGame, type StudyJobStatus } from "@/bindings";
import { pickEngine } from "@/components/panels/coach/coach";
import { runSettings, speedOf, studySettingsAtom, studyUsers } from "@/components/study/selection";
import { sessionsAtom } from "@/state/atoms";
import {
  type AccountSource,
  accountSources,
  type NewGamesInfo,
  newGamesInfo,
  recentGames,
  userResult,
} from "./data";
import type { SharedState } from "./shared";
import { usePolling } from "./usePolling";
import type { OpenGame } from "./WebApp";

const PAGE_SIZE = 30;
const USER_KEY = "web-user";

function formatTime(ms: number) {
  const s = Math.round(ms / 1000);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  return h > 0 ? `${h} h ${m} min` : m > 0 ? `${m} min ${s % 60} s` : `${s} s`;
}

export default function GamesHome({
  shared,
  onOpen,
}: {
  shared: SharedState;
  onOpen: (game: OpenGame) => void;
}) {
  const { t } = useTranslation();
  const sessions = useAtomValue(sessionsAtom);
  const studySettings = useAtomValue(studySettingsAtom);
  const users = useMemo(() => studyUsers(sessions), [sessions]);
  const [userName, setUserName] = useState<string | null>(
    () => localStorage.getItem(USER_KEY) ?? studySettings.user ?? null,
  );
  const user = users.find((u) => u.name === userName) ?? users[0];

  const [sources, setSources] = useState<AccountSource[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const reload = useCallback(async () => {
    if (!user || !shared.databasesDir) return;
    try {
      setSources(await accountSources(user, sessions, shared.databasesDir));
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [user, sessions, shared.databasesDir]);
  useEffect(() => {
    setSources(null);
    reload();
  }, [reload]);

  if (users.length === 0) {
    return (
      <Container size="sm" py="md">
        <Alert color="yellow">{t("Web.NoAccounts")}</Alert>
      </Container>
    );
  }

  return (
    <Container size="sm" py="md" px="sm">
      <Stack gap="md">
        <Group justify="space-between" wrap="nowrap">
          <Title order={3}>En Croissant</Title>
          {users.length > 1 && (
            <Select
              size="sm"
              w={180}
              allowDeselect={false}
              data={users.map((u) => u.name)}
              value={user.name}
              onChange={(v) => {
                if (!v) return;
                localStorage.setItem(USER_KEY, v);
                setUserName(v);
              }}
            />
          )}
        </Group>
        {!shared.databasesDir && <Alert color="red">{t("Web.NoDesktop")}</Alert>}
        {error && <Alert color="red">{error}</Alert>}
        {sources === null ? (
          <Loader mx="auto" />
        ) : (
          <>
            <Accounts sources={sources} databasesDir={shared.databasesDir} onUpdated={reload} />
            <NewGames sources={sources} shared={shared} />
            {/* Chiave: dopo un aggiornamento l'elenco riparte dalla prima pagina. */}
            <GameList
              key={sources.map((s) => `${s.file}:${s.info?.game_count ?? 0}`).join("|")}
              sources={sources}
              onOpen={onOpen}
            />
          </>
        )}
      </Stack>
    </Container>
  );
}

// ---------------------------------------------------------------------------
// Aggiornamento dei database degli account
// ---------------------------------------------------------------------------

function siteName(site: AccountSource["site"]) {
  return site === "lichess" ? "Lichess" : "Chess.com";
}

function Accounts({
  sources,
  databasesDir,
  onUpdated,
}: {
  sources: AccountSource[];
  databasesDir: string | null;
  onUpdated: () => void;
}) {
  const { t } = useTranslation();
  return (
    <Card withBorder padding="sm">
      <Stack gap="xs">
        <Text fw={600}>{t("Web.Accounts")}</Text>
        {sources.map((s) => (
          <AccountRow key={s.file} source={s} databasesDir={databasesDir} onUpdated={onUpdated} />
        ))}
      </Stack>
    </Card>
  );
}

function AccountRow({
  source,
  databasesDir,
  onUpdated,
}: {
  source: AccountSource;
  databasesDir: string | null;
  onUpdated: () => void;
}) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const progressId = `web_update_${source.site}_${source.username}`;
  const progress = usePolling(
    async () => (await commands.getProgress(progressId))?.progress ?? 0,
    busy,
    700,
  );

  async function update() {
    if (!databasesDir) return;
    setBusy(true);
    setError(null);
    const res = await commands
      .webUpdateAccount(source.site, source.username, source.token, databasesDir)
      .catch((e) => ({ status: "error" as const, error: String(e) }));
    setBusy(false);
    if (res.status === "error") setError(res.error);
    onUpdated();
  }

  return (
    <Stack gap={4}>
      <Group justify="space-between" wrap="nowrap">
        <div>
          <Text size="sm" fw={500}>
            {source.username} · {siteName(source.site)}
          </Text>
          <Text size="xs" c="dimmed">
            {source.info
              ? t("Web.GameCount", { n: source.info.game_count })
              : t("Web.NotDownloaded")}
          </Text>
        </div>
        <Button
          size="xs"
          variant="light"
          leftSection={<IconDownload size="1rem" />}
          loading={busy}
          disabled={!databasesDir}
          onClick={update}
        >
          {t("Web.Update")}
        </Button>
      </Group>
      {busy && <Progress value={progress ?? 0} size="sm" animated striped />}
      {error && (
        <Text size="xs" c="red">
          {error}
        </Text>
      )}
    </Stack>
  );
}

// ---------------------------------------------------------------------------
// Analisi in blocco delle partite nuove
// ---------------------------------------------------------------------------

function NewGames({ sources, shared }: { sources: AccountSource[]; shared: SharedState }) {
  const { t } = useTranslation();
  const settings = useAtomValue(studySettingsAtom);
  const [info, setInfo] = useState<NewGamesInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState<StudyJobStatus | null>(null);

  const load = useCallback(async () => {
    try {
      const data = await newGamesInfo(sources, settings);
      setInfo(data);
      setError(null);
      // Partite analizzate e non ancora classificate (anche da analisi appena finite): si
      // classificano qui, come fa il piano di studi quando si apre.
      if (data.toClassify.length > 0) await commands.studyClassify(data.toClassify);
    } catch (e) {
      setError(String(e));
    }
  }, [sources, settings]);
  useEffect(() => {
    load();
  }, [load]);

  // Stato dell'analisi (anche se avviata dal desktop): aggiornato ogni secondo mentre gira.
  useEffect(() => {
    let alive = true;
    let wasRunning = false;
    const poll = async () => {
      const s = await commands.studyStatus().catch(() => null);
      if (!alive) return;
      setStatus(s);
      // Analisi finita: si ricalcolano le partite nuove (qualche secondo, intanto il caricamento).
      if (wasRunning && s && !s.running) {
        setInfo(null);
        load();
      }
      wasRunning = !!s?.running;
    };
    poll();
    const id = setInterval(poll, 1000);
    return () => {
      alive = false;
      clearInterval(id);
    };
  }, [load]);

  const run = runSettings(settings);
  const engine = pickEngine(shared.engines, run.engine);
  const running = !!status?.running;

  async function start() {
    if (!engine || !info) return;
    setError(null);
    const res = await commands.studyStart({
      engine: engine.path,
      workers: run.workers,
      fastDepth: run.fastDepth,
      deepDepth: run.deepDepth,
      games: info.newGames,
    });
    if (res.status === "error") setError(res.error);
    else setStatus(await commands.studyStatus());
  }

  const percent = status?.positionsTotal ? (status.positionsDone / status.positionsTotal) * 100 : 0;

  return (
    <Card withBorder padding="sm">
      <Stack gap="xs">
        <Text fw={600}>{t("Web.NewGames")}</Text>
        {error && (
          <Text size="sm" c="red">
            {error}
          </Text>
        )}
        {running && status ? (
          <>
            <Progress value={percent} size="lg" striped animated={!status.paused} />
            <Text size="xs" c="dimmed">
              {t("Study.Run.Games", { done: status.gamesDone, total: status.gamesTotal })}
              {status.etaMs != null && !status.paused
                ? ` · ${t("Study.Run.Remaining", { time: formatTime(status.etaMs) })}`
                : ""}
              {status.paused ? ` · ${t("Study.Run.Paused")}` : ""}
            </Text>
            <Group gap="xs">
              <Button
                size="xs"
                variant="light"
                leftSection={
                  status.paused ? <IconPlayerPlay size="1rem" /> : <IconPlayerPause size="1rem" />
                }
                onClick={() => commands.studyPause(!status.paused)}
              >
                {status.paused ? t("Study.Run.Resume") : t("Study.Run.Pause")}
              </Button>
              <Button
                size="xs"
                variant="light"
                color="red"
                leftSection={<IconX size="1rem" />}
                onClick={() => commands.studyCancel()}
              >
                {t("Web.Stop")}
              </Button>
            </Group>
          </>
        ) : info === null ? (
          <Loader size="sm" />
        ) : !info.latestAnalyzed ? (
          <Text size="sm" c="dimmed">
            {t("Web.NewGamesNever")}
          </Text>
        ) : info.newGames.length === 0 ? (
          <Text size="sm" c="dimmed">
            {t("Web.NewGamesNone", { date: info.latestAnalyzed })}
          </Text>
        ) : (
          <>
            <Text size="sm">
              {t("Study.Verify.NewGames", {
                n: info.newGames.length,
                date: info.latestAnalyzed,
              })}
            </Text>
            {!engine && (
              <Text size="sm" c="red">
                {t("Coach.NoEngine")}
              </Text>
            )}
            <Button disabled={!engine} onClick={start}>
              {t("Study.Run.Start", { n: info.newGames.length })}
            </Button>
          </>
        )}
        {!running && status?.finished && (
          <Text size="xs" c="dimmed">
            {t("Study.Run.Done", {
              n: status.gamesDone,
              time: formatTime(status.elapsedMs),
            })}
          </Text>
        )}
      </Stack>
    </Card>
  );
}

// ---------------------------------------------------------------------------
// Elenco delle partite
// ---------------------------------------------------------------------------

const RESULT_COLOR = { win: "green", draw: "gray", loss: "red" } as const;

function GameList({
  sources,
  onOpen,
}: {
  sources: AccountSource[];
  onOpen: (game: OpenGame) => void;
}) {
  const { t } = useTranslation();
  const available = sources.filter((s) => s.info);
  const [selected, setSelected] = useState<string | null>(available[0]?.file ?? null);
  const source = available.find((s) => s.file === selected) ?? available[0];
  const [games, setGames] = useState<NormalizedGame[]>([]);
  const [page, setPage] = useState(1);
  const [more, setMore] = useState(true);
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    if (!source) return;
    let alive = true;
    setLoading(true);
    recentGames(source, page, PAGE_SIZE)
      .then((list) => {
        if (!alive) return;
        setGames((prev) => (page === 1 ? list : [...prev, ...list]));
        setMore(list.length === PAGE_SIZE);
      })
      .finally(() => alive && setLoading(false));
    return () => {
      alive = false;
    };
  }, [source, page]);

  if (!source) return null;

  return (
    <Card withBorder padding="sm">
      <Stack gap="xs">
        <Group justify="space-between">
          <Text fw={600}>{t("Web.Games")}</Text>
          {available.length > 1 && (
            <SegmentedControl
              size="xs"
              value={source.file}
              onChange={(v) => {
                setSelected(v);
                setPage(1);
                setGames([]);
              }}
              data={available.map((s) => ({ value: s.file, label: siteName(s.site) }))}
            />
          )}
        </Group>
        {games.map((g) => {
          const white = g.white.toLowerCase() === source.username.toLowerCase();
          const opponent = white ? g.black : g.white;
          const opponentElo = white ? g.black_elo : g.white_elo;
          const result = userResult(g, source.username);
          const analyzed = g.moves.includes("%eval");
          const explained = g.moves.includes("Coach:");
          return (
            <UnstyledButton
              key={g.id}
              onClick={() => onOpen({ source, game: g })}
              py={6}
              style={{ borderTop: "1px solid var(--mantine-color-dark-4)" }}
            >
              <Group justify="space-between" wrap="nowrap" gap="xs">
                <Group gap="xs" wrap="nowrap" style={{ minWidth: 0 }}>
                  <div
                    style={{
                      width: 12,
                      height: 12,
                      flex: "none",
                      borderRadius: "50%",
                      border: "1px solid var(--mantine-color-dark-2)",
                      background: white ? "#f1f1f1" : "#222",
                    }}
                  />
                  <div style={{ minWidth: 0 }}>
                    <Text size="sm" truncate>
                      {opponent}
                      {opponentElo ? ` (${opponentElo})` : ""}
                    </Text>
                    <Text size="xs" c="dimmed">
                      {g.date ?? ""} · {speedOf(g.time_control) ?? g.time_control ?? ""}
                    </Text>
                  </div>
                </Group>
                <Group gap={4} wrap="nowrap">
                  {explained ? (
                    <Badge size="xs" variant="light" color="violet">
                      {t("Web.Badge.Coach")}
                    </Badge>
                  ) : analyzed ? (
                    <Badge size="xs" variant="light" color="blue">
                      {t("Web.Badge.Analyzed")}
                    </Badge>
                  ) : null}
                  {result && (
                    <Badge size="sm" color={RESULT_COLOR[result]}>
                      {t(`Web.Result.${result}`)}
                    </Badge>
                  )}
                </Group>
              </Group>
            </UnstyledButton>
          );
        })}
        {loading && <Loader size="sm" mx="auto" />}
        {!loading && more && games.length > 0 && (
          <Button variant="subtle" onClick={() => setPage((p) => p + 1)}>
            {t("Web.More")}
          </Button>
        )}
      </Stack>
    </Card>
  );
}
