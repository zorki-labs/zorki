import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronUp,
  Copy,
  FileText,
  Info,
} from 'lucide-react';
import { useState } from 'react';
import { Badge, Breadcrumb, Button, Table, Tip } from './components/ui';
import type { Review, ServerSide } from './gen/zorki_pb';
import { ChangeKind, MembershipDelta, Transport } from './gen/zorki_pb';
import type { Target } from './view';
import {
  enabledOf,
  includes,
  partial,
  statusOf,
  titleOf,
  transportOf,
} from './view';

type Field = 'allow' | 'deny';
const fieldLabel = { allow: 'Allow list', deny: 'Deny list' };
const fieldKey = { allow: 'enabled_tools', deny: 'disabled_tools' };

export function SelectionHeading({
  target,
  comparison,
  id = 'selection-title',
}: {
  target: Target;
  comparison: boolean;
  id?: string;
}) {
  const status = statusOf(target, comparison);
  const name = titleOf(target);
  return (
    <header className="selection-heading">
      <Breadcrumb
        segments={[
          target.assistant,
          target.server.name,
          ...(target.tool ? ['Tool rule'] : []),
        ]}
      />
      <div className="selection-line">
        <h2
          className={name.length > 40 ? 'long-title' : undefined}
          tabIndex={-1}
          id={id}
        >
          <bdi>{name}</bdi>
        </h2>
        <Badge tone={status.tone}>
          <span aria-hidden="true">{status.sign}</span>
          {status.label}
        </Badge>
      </div>
    </header>
  );
}

export function Coverage({
  target,
  comparison,
}: {
  target: Target;
  comparison: boolean;
}) {
  const { before, current } = target.server;
  if (!partial(before) && !partial(current)) return null;
  return (
    <div className="coverage">
      <AlertTriangle aria-hidden="true" />
      <div>
        <strong>Partial analysis</strong>
        {[
          ['Before', before],
          [comparison ? 'After' : 'Current', current],
        ].map(([role, side]) => {
          const snapshot = side as ServerSide | undefined;
          if (!partial(snapshot)) return null;
          return (
            <p key={String(role)}>
              <b>{String(role)}.</b>{' '}
              {[
                snapshot?.otherServerSettings &&
                  'Additional server settings are outside the supported fields.',
                snapshot?.transport === Transport.UNSPECIFIED &&
                  'No supported transport could be determined.',
                snapshot?.transport === Transport.AMBIGUOUS &&
                  'Both transport settings were declared.',
              ]
                .filter(Boolean)
                .join(' ')}
            </p>
          );
        })}
      </div>
    </div>
  );
}

function sides(report: Review, target: Target) {
  return [
    ...(report.before
      ? [
          {
            role: 'Before',
            filename: report.before.filename,
            side: target.server.before,
          },
        ]
      : []),
    {
      role: report.before ? 'After' : 'Current',
      filename: target.local?.location ?? report.current?.filename ?? '',
      side: target.server.current,
    },
  ];
}

function SourceHeading({
  role,
  filename,
  note,
}: {
  role: string;
  filename: string;
  note?: string;
}) {
  return (
    <div className="source-heading">
      <div>
        <strong>{role}</strong>
        <code>
          <FileText aria-hidden="true" />
          <bdi>{filename}</bdi>
        </code>
      </div>
      {note && <span>{note}</span>}
    </div>
  );
}

function KeyLine({
  label,
  settingKey,
  announce,
}: {
  label: string;
  settingKey: string;
  announce: (message: string) => void;
}) {
  const [copied, setCopied] = useState(false);
  const name = copied ? 'Key copied' : `Copy ${label.toLowerCase()} key`;
  return (
    <div className="key-line">
      <span>{label}</span>
      <code>
        <bdi>{settingKey}</bdi>
      </code>
      <Tip label={name}>
        <Button
          variant="ghost"
          size="icon"
          aria-label={name}
          onClick={async () => {
            try {
              await navigator.clipboard.writeText(settingKey);
              setCopied(true);
              announce('Setting key copied.');
            } catch {
              announce(
                'Clipboard unavailable. Select the key to copy it manually.',
              );
            }
          }}
        >
          {copied ? <Check /> : <Copy />}
        </Button>
      </Tip>
    </div>
  );
}

function keysFor(target: Target, fields: Field[]) {
  const base = target.server.settingKey;
  if (fields.length)
    return fields.map((field) => [
      fieldLabel[field],
      `${base}.${fieldKey[field]}`,
    ]);
  if (target.change?.kind === ChangeKind.TRANSPORT_CHANGED) {
    return [
      { label: 'Before', side: target.server.before },
      { label: 'After', side: target.server.current },
    ].flatMap(({ label, side }) =>
      (side?.transportKeys ?? []).map((key) => [label, `${base}.${key}`]),
    );
  }
  if (
    target.change?.kind === ChangeKind.SERVER_ENABLED ||
    target.change?.kind === ChangeKind.SERVER_DISABLED
  ) {
    return [['Server state', `${base}.enabled`]];
  }
  return [['Server', base]];
}

function listNote(side: ServerSide | undefined, field: Field, length: number) {
  if (!side) return 'Server absent';
  if (!(field === 'allow' ? side.hasAllowList : side.hasDenyList))
    return 'List omitted';
  return length
    ? `${length} ${length === 1 ? 'entry' : 'entries'}`
    : 'Empty list []';
}

function Member({
  name,
  present,
  delta,
}: {
  name: string;
  present: boolean;
  delta: MembershipDelta;
}) {
  const isAdded = delta === MembershipDelta.ADDED && present;
  const isRemoved = delta === MembershipDelta.REMOVED && present;
  return (
    <td
      className={
        isAdded ? 'delta-added' : isRemoved ? 'delta-removed' : undefined
      }
    >
      <span className="diff-sign" aria-hidden="true">
        {isAdded ? '+' : isRemoved ? '−' : ''}
      </span>
      {present ? (
        <>
          {isAdded && <span className="sr-only">Added </span>}
          {isRemoved && <span className="sr-only">Removed </span>}
          <code>
            <bdi>{JSON.stringify(name)}</bdi>
          </code>
        </>
      ) : (
        <>
          <span className="absent" aria-hidden="true">
            —
          </span>
          <span className="sr-only">Absent from list</span>
        </>
      )}
    </td>
  );
}

function ListEvidence({
  report,
  target,
  field,
  compact = false,
}: {
  report: Review;
  target: Target;
  field: Field;
  compact?: boolean;
}) {
  const sources = sides(report, target);
  const tools = target.server.tools.filter(
    (tool) => includes(tool.before, field) || includes(tool.current, field),
  );
  const delta = (tool: (typeof tools)[number]) =>
    field === 'allow' ? tool.allowDelta : tool.denyDelta;
  const canFold = tools.some(
    (tool) => tool !== target.tool && delta(tool) === MembershipDelta.UNCHANGED,
  );
  const canExpand = !!report.before && canFold;
  const [fold, setFold] = useState(compact || tools.length > 24);
  const rows =
    fold && canExpand
      ? tools.filter(
          (tool) =>
            tool === target.tool || delta(tool) !== MembershipDelta.UNCHANGED,
        )
      : tools;
  const hidden = tools.length - rows.length;
  return (
    <section className="evidence-block">
      <Table caption={`${fieldLabel[field]} by source`}>
        <thead>
          <tr>
            {sources.map((source) => (
              <th key={source.role} scope="col">
                <SourceHeading
                  {...source}
                  note={listNote(
                    source.side,
                    field,
                    tools.filter((tool) =>
                      includes(
                        source.role === 'Before' ? tool.before : tool.current,
                        field,
                      ),
                    ).length,
                  )}
                />
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((tool) => (
            <tr
              key={tool.name}
              className={tool === target.tool ? 'active-row' : undefined}
            >
              {report.before && (
                <Member
                  name={tool.name}
                  present={includes(tool.before, field)}
                  delta={delta(tool)}
                />
              )}
              <Member
                name={tool.name}
                present={includes(tool.current, field)}
                delta={delta(tool)}
              />
            </tr>
          ))}
          {!rows.length && (
            <tr>
              {sources.map((source) => (
                <td className="empty-value" key={source.role}>
                  {tools.length
                    ? 'No changed entries shown'
                    : listNote(source.side, field, 0)}
                </td>
              ))}
            </tr>
          )}
        </tbody>
      </Table>
      {canExpand && (
        <div className="evidence-footer">
          <Button
            variant="ghost"
            aria-expanded={!fold}
            onClick={() => setFold((value) => !value)}
          >
            {fold ? <ChevronDown /> : <ChevronUp />}
            {hidden
              ? `Show ${hidden} unchanged ${hidden === 1 ? 'entry' : 'entries'}`
              : 'Fold unchanged entries'}
          </Button>
        </div>
      )}
    </section>
  );
}

function FactEvidence({ report, target }: { report: Review; target: Target }) {
  const type = target.change?.kind;
  const columns = sides(report, target);
  return (
    <div
      className={`fact-grid evidence-block ${columns.length === 1 ? 'current-only' : ''}`}
    >
      {columns.map((source) => (
        <section key={source.role}>
          <div className="fact-head">
            <SourceHeading {...source} />
          </div>
          <div className="fact-value">
            {source.side ? (
              type === ChangeKind.TRANSPORT_CHANGED ? (
                <strong>{transportOf(source.side)}</strong>
              ) : (
                <>
                  <strong>{enabledOf(source.side)}</strong>
                  <span>
                    {type === ChangeKind.SERVER_ENABLED ||
                    type === ChangeKind.SERVER_DISABLED
                      ? source.side.enabled === undefined
                        ? 'Setting omitted'
                        : `Declared value ${source.side.enabled}`
                      : transportOf(source.side)}
                  </span>
                  {target.local &&
                    !source.side.hasAllowList &&
                    !source.side.hasDenyList && (
                      <span>No explicit tool list</span>
                    )}
                </>
              )
            ) : (
              'Server absent from this snapshot'
            )}
          </div>
        </section>
      ))}
    </div>
  );
}

function Scope({ target }: { target: Target }) {
  let fact = 'This is the server’s declared configuration.';
  let next =
    'Check that the server setting matches the intended configuration.';
  const current = target.tool?.current;
  if (target.tool) {
    if (current?.listed && current.excluded)
      fact =
        'The rule appears in both lists. The deny list takes precedence, so the declared filter excludes it.';
    else if (current?.excluded)
      fact = 'The deny list excludes this rule in the current snapshot.';
    else if (!target.server.current)
      fact = 'This rule belongs to the removed server in the Before snapshot.';
    else if (current?.listed)
      fact = 'The current snapshot lists this tool in the declared allow list.';
    else fact = 'The current snapshot has no explicit rule for this tool.';
    next = 'Check that the list membership is intentional.';
  } else if (target.change?.kind === ChangeKind.ALLOW_LIST_CHANGED) {
    fact = target.server.current?.hasAllowList
      ? 'The current snapshot declares an explicit allow list.'
      : 'The explicit allow list was removed. The available tool set remains unknown.';
  } else if (target.change?.kind === ChangeKind.TRANSPORT_CHANGED) {
    fact = 'The declared connection category changed.';
    next = 'Check the expected transport in both source files.';
  } else if (
    target.change?.kind === ChangeKind.SERVER_ADDED ||
    target.change?.kind === ChangeKind.SERVER_REMOVED
  ) {
    fact = target.server.current
      ? 'The server appears only in After.'
      : 'The server appears only in Before.';
    next = 'Check that the change to this server’s presence was intentional.';
  }
  return (
    <section className="scope" aria-labelledby="scope-title">
      <Info aria-hidden="true" />
      <div>
        <h3 id="scope-title">What this tells you</h3>
        <p>
          {fact} Tool availability, account permissions, and actual tool use
          remain unverified.
        </p>
        <p>
          <strong>{next}</strong>
        </p>
      </div>
    </section>
  );
}

export function Evidence({
  report,
  target,
  announce,
}: {
  report: Review;
  target: Target;
  announce: (message: string) => void;
}) {
  const fields: Field[] = target.tool
    ? (['allow', 'deny'] as const).filter(
        (field) =>
          includes(target.tool?.before, field) ||
          includes(target.tool?.current, field),
      )
    : target.change?.kind === ChangeKind.ALLOW_LIST_CHANGED
      ? ['allow']
      : [];
  const serverOverview =
    !target.tool &&
    target.supportsToolRules &&
    (!target.change ||
      target.change.kind === ChangeKind.SERVER_ADDED ||
      target.change.kind === ChangeKind.SERVER_REMOVED);
  return (
    <article className="detail-content">
      <SelectionHeading target={target} comparison={!!report.before} />
      <div className="key-strip">
        {keysFor(target, fields).map(([label, key]) => (
          <KeyLine
            key={`${label}:${key}`}
            label={label}
            settingKey={key}
            announce={announce}
          />
        ))}
      </div>
      <Coverage target={target} comparison={!!report.before} />
      {fields.length ? (
        fields.map((field) => (
          <div className="list-section" key={field}>
            {fields.length > 1 && <h3>{fieldLabel[field]}</h3>}
            <ListEvidence
              report={report}
              target={target}
              field={field}
              compact={fields.length > 1}
            />
          </div>
        ))
      ) : (
        <FactEvidence report={report} target={target} />
      )}
      {serverOverview &&
        (['allow', 'deny'] as const).map((field) => (
          <div className="list-section" key={field}>
            <h3>{fieldLabel[field]}</h3>
            <KeyLine
              label={fieldLabel[field]}
              settingKey={`${target.server.settingKey}.${fieldKey[field]}`}
              announce={announce}
            />
            <ListEvidence
              report={report}
              target={target}
              field={field}
              compact
            />
          </div>
        ))}
      <Scope target={target} />
    </article>
  );
}
