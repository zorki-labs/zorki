import type { Tone } from './components/ui';
import type {
  Change,
  LocalSource,
  Review,
  Rule,
  Server,
  ServerSide,
  Tool,
} from './gen/zorki_pb';
import { ChangeKind, MembershipDelta, Transport } from './gen/zorki_pb';

export type Target = {
  id: string;
  server: Server;
  tool?: Tool;
  change?: Change;
  local?: LocalSource;
  assistant: string;
  supportsToolRules: boolean;
};
export type Group = {
  server: Server;
  anchor: Target;
  entries: Target[];
  changes: number;
};
export type Status = { label: string; sign: string; tone: Tone };

const toolId = (server: number, tool: number) => `tool-${server}-${tool}`;
const serverId = (server: number) => `server-${server}`;
const changeId = (change: Change) =>
  change.toolIndex === undefined
    ? `server-${change.serverIndex}-${change.kind}`
    : toolId(change.serverIndex, change.toolIndex);

export function indexReport(report: Review) {
  const byServer = new Map<number, Change[]>();
  for (const change of report.changes) {
    const list = byServer.get(change.serverIndex);
    if (list) list.push(change);
    else byServer.set(change.serverIndex, [change]);
  }
  const targets = new Map<string, Target>();
  const servers = report.discovery
    ? report.discovery.sources.flatMap((local) =>
        local.servers.map((server) => ({ server, local })),
      )
    : report.servers.map((server) => ({ server, local: undefined }));
  const groups = servers.map(({ server, local }, serverIndex): Group => {
    const source = local ? local.source : report.current;
    const put = (item: Omit<Target, 'assistant' | 'supportsToolRules'>) => {
      const target = {
        ...item,
        local,
        assistant: local?.assistant || source?.assistant || 'Configuration',
        supportsToolRules: source?.supportsToolRules ?? false,
      };
      targets.set(item.id, target);
      return target;
    };
    const changes = byServer.get(serverIndex) ?? [];
    const byTool = new Map(
      changes
        .filter((change) => change.toolIndex !== undefined)
        .map((change) => [change.toolIndex, change]),
    );
    const settings = changes
      .filter((change) => change.toolIndex === undefined)
      .map((change) => put({ id: changeId(change), change, server }));
    const tools = server.tools.map((tool, i) =>
      put({ id: toolId(serverIndex, i), server, tool, change: byTool.get(i) }),
    );
    const anchor = settings[0] ?? put({ id: serverId(serverIndex), server });
    return {
      server,
      anchor,
      entries: [...settings.slice(1), ...tools],
      changes: changes.length,
    };
  });
  const changes = report.changes
    .map((change) => targets.get(changeId(change)))
    .filter((target) => target !== undefined);
  const initial = report.demo
    ? (changes.find(
        (target) =>
          target.tool?.name === 'issues.update' &&
          target.server.name === 'tracker',
      ) ?? changes[0])
    : changes[0];
  return {
    groups,
    targets,
    changes,
    initial: initial?.id ?? groups[0]?.anchor.id,
  };
}

export function titleOf(target: Target) {
  return target.tool?.name ?? target.server.name;
}

export function transportOf(side?: ServerSide) {
  switch (side?.transport) {
    case Transport.STDIO:
      return 'stdio';
    case Transport.STREAMABLE_HTTP:
      return 'Streamable HTTP';
    case Transport.REMOTE:
      return 'Remote (protocol unspecified)';
    case Transport.SSE:
      return 'SSE';
    case Transport.WEB_SOCKET:
      return 'WebSocket';
    case Transport.AMBIGUOUS:
      return 'Ambiguous transport';
    default:
      return 'Transport unspecified';
  }
}

export function enabledOf(side: ServerSide) {
  return side.enabled === undefined
    ? side.defaultEnabled === true
      ? 'Enabled by default'
      : 'Unknown'
    : side.enabled
      ? 'Enabled'
      : 'Disabled';
}

export function statusOf(target: Target, comparison: boolean): Status {
  const { tool, change, server } = target;
  if (tool) {
    if (!server.current)
      return { label: 'Before only', sign: '−', tone: 'removed' };
    if (!comparison)
      return tool.current?.excluded
        ? { label: 'Excluded', sign: '⊘', tone: 'warning' }
        : { label: 'Allow-listed', sign: '·', tone: 'neutral' };
    if (!server.before)
      return { label: 'After only', sign: '+', tone: 'added' };
    if (!change) return { label: 'Unchanged', sign: '·', tone: 'neutral' };
    if (!tool.current)
      return { label: 'Rule removed', sign: '−', tone: 'removed' };
    if (tool.current.listed && tool.current.excluded)
      return { label: 'Excluded by deny list', sign: '⊘', tone: 'warning' };
    if (tool.denyDelta === MembershipDelta.ADDED)
      return { label: 'Added to deny list', sign: '+', tone: 'warning' };
    if (tool.allowDelta === MembershipDelta.ADDED)
      return { label: 'Added to allow list', sign: '+', tone: 'added' };
    return { label: 'Rule modified', sign: '~', tone: 'warning' };
  }
  switch (change?.kind) {
    case ChangeKind.SERVER_ADDED:
      return { label: 'Server added', sign: '+', tone: 'added' };
    case ChangeKind.SERVER_REMOVED:
      return { label: 'Removed · Before', sign: '−', tone: 'removed' };
    case ChangeKind.SERVER_ENABLED:
      return { label: 'Enabled', sign: '~', tone: 'warning' };
    case ChangeKind.SERVER_DISABLED:
      return { label: 'Disabled', sign: '⊘', tone: 'neutral' };
    case ChangeKind.TRANSPORT_CHANGED:
      return { label: 'Transport changed', sign: '~', tone: 'warning' };
    case ChangeKind.ALLOW_LIST_CHANGED:
      return server.current?.hasAllowList
        ? { label: 'Allow list declared', sign: '+', tone: 'added' }
        : { label: 'Allow list removed', sign: '−', tone: 'removed' };
    default:
      return server.current?.enabled === false
        ? { label: 'Disabled', sign: '⊘', tone: 'neutral' }
        : { label: 'Server settings', sign: '·', tone: 'neutral' };
  }
}

export function partial(side?: ServerSide) {
  return (
    !!side &&
    (side.otherServerSettings ||
      side.transport === Transport.UNSPECIFIED ||
      side.transport === Transport.AMBIGUOUS)
  );
}

export function includes(rule: Rule | undefined, field: 'allow' | 'deny') {
  return field === 'allow' ? !!rule?.listed : !!rule?.excluded;
}
