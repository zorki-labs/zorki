import { Dialog } from '@base-ui/react/dialog';
import { Menu } from '@base-ui/react/menu';
import { Tabs } from '@base-ui/react/tabs';
import { Tooltip } from '@base-ui/react/tooltip';
import {
  ArrowDownUp,
  ArrowLeft,
  ArrowRight,
  Check,
  FilePlus2,
  FileText,
  GitCompare,
  GitFork,
  Monitor,
  Moon,
  ScanLine,
  ShieldCheck,
  Sun,
  X,
} from 'lucide-react';
import type { CSSProperties, FormEvent, PointerEvent } from 'react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { connect, errorText, fileMessage } from './api';
import { Badge, Button, Tab, TabsList, Tip } from './components/ui';
import { Evidence } from './evidence';
import type { Filter } from './explorer';
import { Explorer } from './explorer';
import type {
  ConfigurationFormat,
  LocalDiscovery,
  LocalSource,
  Review,
} from './gen/zorki_pb';
import { SourceStatus } from './gen/zorki_pb';
import { Graph } from './graph';
import { indexReport } from './view';

const client = connect();
const themes = ['system', 'light', 'dark'] as const;
type Theme = (typeof themes)[number];

function initialTheme(): Theme {
  const saved = localStorage.getItem('zorki-theme');
  return saved === 'light' || saved === 'dark' ? saved : 'system';
}

function ThemeControl() {
  const [theme, setTheme] = useState(initialTheme);
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    localStorage.setItem('zorki-theme', theme);
  }, [theme]);
  const Icon = theme === 'light' ? Sun : theme === 'dark' ? Moon : Monitor;
  return (
    <Menu.Root>
      <Tip label="Appearance">
        <Menu.Trigger
          render={
            <Button
              size="icon"
              variant="ghost"
              aria-label={`Appearance: ${theme}`}
            />
          }
        >
          <Icon aria-hidden="true" />
        </Menu.Trigger>
      </Tip>
      <Menu.Portal>
        <Menu.Positioner align="end" sideOffset={7} className="menu-positioner">
          <Menu.Popup className="menu-popup">
            <Menu.Group>
              <Menu.GroupLabel>Appearance</Menu.GroupLabel>
              <Menu.RadioGroup
                value={theme}
                onValueChange={(value) => {
                  if (
                    value === 'system' ||
                    value === 'light' ||
                    value === 'dark'
                  )
                    setTheme(value);
                }}
              >
                {themes.map((option) => (
                  <Menu.RadioItem key={option} value={option} closeOnClick>
                    {option === 'system' ? (
                      <Monitor />
                    ) : option === 'light' ? (
                      <Sun />
                    ) : (
                      <Moon />
                    )}
                    <span>{option[0].toUpperCase() + option.slice(1)}</span>
                    <Menu.RadioItemIndicator>
                      <Check />
                    </Menu.RadioItemIndicator>
                  </Menu.RadioItem>
                ))}
              </Menu.RadioGroup>
            </Menu.Group>
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}

function FileField({
  snapshotRole,
  file,
  onFile,
}: {
  snapshotRole: string;
  file: File | null;
  onFile: (value: File | null) => void;
}) {
  const id = `input-${snapshotRole.toLowerCase()}`;
  return (
    <div className="file-field" data-slot="file-upload">
      <label htmlFor={id}>
        {snapshotRole}{' '}
        <span>{snapshotRole === 'Current' ? 'required' : 'optional'}</span>
      </label>
      <div className="file-control">
        <FileText aria-hidden="true" />
        <span>
          {file ? <bdi>{file.name}</bdi> : 'Choose a configuration file'}
        </span>
        <input
          id={id}
          type="file"
          onChange={(event) => onFile(event.target.files?.item(0) ?? null)}
        />
      </div>
      {file && (
        <Button
          variant="ghost"
          size="icon"
          aria-label={`Clear ${snapshotRole.toLowerCase()} file`}
          onClick={() => {
            const field = document.getElementById(
              id,
            ) as HTMLInputElement | null;
            if (field) field.value = '';
            onFile(null);
            field?.focus();
          }}
        >
          <X />
        </Button>
      )}
    </div>
  );
}

function OpenFiles({
  formats,
  onLoad,
}: {
  formats: ConfigurationFormat[];
  onLoad: (report: Review) => void;
}) {
  const [open, setOpen] = useState(false);
  const [current, setCurrent] = useState<File | null>(null);
  const [before, setBefore] = useState<File | null>(null);
  const [format, setFormat] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  function close() {
    setOpen(false);
    setCurrent(null);
    setBefore(null);
    setFormat('');
    setError('');
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!client || !current || busy) return;
    setBusy(true);
    setError('');
    try {
      const [currentMessage, beforeMessage] = await Promise.all([
        fileMessage(current),
        before ? fileMessage(before) : undefined,
      ]);
      const report = await client.analyze({
        current: currentMessage,
        before: beforeMessage,
        format,
      });
      onLoad(report);
      close();
    } catch (reason) {
      setError(errorText(reason));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog.Root
      open={open}
      onOpenChange={(next) => {
        if (busy) return;
        if (next) setOpen(true);
        else close();
      }}
    >
      <Dialog.Trigger render={<Button variant="primary" disabled={!client} />}>
        <FilePlus2 /> Open files
      </Dialog.Trigger>
      <Dialog.Portal>
        <Dialog.Backdrop className="dialog-backdrop" />
        <Dialog.Popup className="dialog-popup">
          <div className="dialog-title">
            <div>
              <Dialog.Title>Open configuration</Dialog.Title>
              <Dialog.Description>
                Choose a current snapshot. Add a Before file to compare.
              </Dialog.Description>
            </div>
            <Dialog.Close
              render={
                <Button
                  variant="ghost"
                  size="icon"
                  aria-label="Close dialog"
                  disabled={busy}
                />
              }
            >
              <X />
            </Dialog.Close>
          </div>
          <form onSubmit={submit}>
            <div className="file-fields">
              <div className="file-field">
                <label htmlFor="configuration-format">Format</label>
                <select
                  id="configuration-format"
                  value={format}
                  onChange={(event) => setFormat(event.target.value)}
                >
                  <option value="">From filename</option>
                  {formats.map((item) => (
                    <option key={item.id} value={item.id}>
                      {item.assistant}
                    </option>
                  ))}
                </select>
              </div>
              <FileField
                snapshotRole="Current"
                file={current}
                onFile={setCurrent}
              />
              <FileField
                snapshotRole="Before"
                file={before}
                onFile={setBefore}
              />
              <p className="file-note">
                <ShieldCheck aria-hidden="true" /> Read-only local analysis. Up
                to 1 MiB per file.
              </p>
              {error && (
                <p className="form-error" role="alert">
                  {error}
                </p>
              )}
            </div>
            <div className="dialog-actions">
              <Dialog.Close render={<Button disabled={busy} />}>
                Cancel
              </Dialog.Close>
              <Button
                type="submit"
                variant="primary"
                disabled={!current || busy}
              >
                {busy
                  ? 'Analyzing…'
                  : before
                    ? 'Compare files'
                    : 'Inspect file'}
              </Button>
            </div>
          </form>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function Resizer({
  width,
  changeWidth,
}: {
  width: number;
  changeWidth: (width: number) => void;
}) {
  const start = useRef<{ x: number; width: number } | null>(null);
  const min = 224,
    max = 500;
  const resize = (value: number) =>
    changeWidth(Math.max(min, Math.min(max, value)));

  function move(event: PointerEvent<HTMLHRElement>) {
    if (start.current)
      resize(start.current.width + event.clientX - start.current.x);
  }

  return (
    <hr
      className="resize-handle"
      aria-label="Resize Explorer"
      aria-orientation="vertical"
      aria-controls="explorer"
      aria-valuenow={width}
      aria-valuemin={min}
      aria-valuemax={max}
      tabIndex={0}
      onKeyDown={(event) => {
        switch (event.key) {
          case 'ArrowLeft':
            resize(width - 16);
            break;
          case 'ArrowRight':
            resize(width + 16);
            break;
          case 'Home':
            resize(min);
            break;
          case 'End':
            resize(max);
            break;
          default:
            return;
        }
        event.preventDefault();
      }}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        start.current = { x: event.clientX, width };
        event.currentTarget.setPointerCapture(event.pointerId);
      }}
      onPointerMove={move}
      onLostPointerCapture={() => {
        start.current = null;
      }}
    />
  );
}

function ReportBar({ report }: { report: Review }) {
  const before = report.before;
  const current = report.current;
  const files = (
    <div className="source-strip">
      {before && (
        <>
          <span>
            <b>Before</b>
            <code>
              <bdi>{before.filename}</bdi>
            </code>
          </span>
          <ArrowRight aria-hidden="true" />
        </>
      )}
      <span>
        <b>{before ? 'After' : 'Current'}</b>
        <code>
          <bdi>{current?.filename}</bdi>
        </code>
      </span>
    </div>
  );
  return (
    <section className="report-bar" aria-labelledby="report-title">
      <div>
        <div className="report-title">
          <h1 id="report-title">
            {before ? 'Configuration comparison' : 'Configuration explorer'}
          </h1>
          {report.demo && <Badge>Demo</Badge>}
        </div>
        {files}
      </div>
      <div className="report-meta">
        {current && (
          <>
            <span>
              {before && before.serverCount !== current.serverCount
                ? `${before.serverCount} → ${current.serverCount}`
                : current.serverCount}{' '}
              servers
              {before && before.serverCount === current.serverCount
                ? ' per snapshot'
                : ''}
            </span>
            {current.supportsToolRules && (
              <span>
                {before && before.ruleCount !== current.ruleCount
                  ? `${before.ruleCount} → ${current.ruleCount}`
                  : current.ruleCount}{' '}
                declared tool rules
              </span>
            )}
          </>
        )}
      </div>
    </section>
  );
}

function statusText(source: LocalSource) {
  switch (source.status) {
    case SourceStatus.AVAILABLE: {
      const count = source.source?.serverCount ?? 0;
      return `${count} ${count === 1 ? 'server' : 'servers'}`;
    }
    case SourceStatus.EMPTY_SECTION:
      return `${source.section} is empty`;
    case SourceStatus.MISSING_SECTION:
      return `${source.section} is absent`;
    default:
      return source.diagnostic || 'Status unknown';
  }
}

function LocalReportBar({
  discovery,
  openDemo,
}: {
  discovery: LocalDiscovery;
  openDemo: () => void;
}) {
  return (
    <section aria-labelledby="report-title">
      <div className="report-bar">
        <div className="report-title">
          <h1 id="report-title">Local configuration</h1>
        </div>
        {!discovery.sources.some((source) => source.servers.length) && (
          <Button onClick={openDemo}>Open demo</Button>
        )}
      </div>
      <ul className="local-sources" aria-label="Checked locations">
        {discovery.sources.map((source) => (
          <li key={source.location}>
            <strong>{source.assistant}</strong>
            <code>{source.location}</code>
            <span>{statusText(source)}</span>
            {source.source?.otherTopLevelSettings && (
              <span className="source-coverage">
                Settings outside <code>{source.section}</code> were skipped.
              </span>
            )}
          </li>
        ))}
      </ul>
      <p className="report-meta">
        User-level declarations only. Project settings, profiles, plugins,
        Skills, and organization settings are outside this report. Assistant
        installation and runtime access remain unverified.
      </p>
    </section>
  );
}

function Workspace({
  report,
  width,
  changeWidth,
  announce,
  openDemo,
}: {
  report: Review;
  width: number;
  changeWidth: (width: number) => void;
  announce: (message: string) => void;
  openDemo: () => void;
}) {
  const index = useMemo(() => indexReport(report), [report]);
  const [selected, setSelected] = useState<string | undefined>(index.initial);
  const [view, setView] = useState('details');
  const [filter, setFilter] = useState<Filter>(
    report.before ? 'changes' : 'all',
  );
  const [query, setQuery] = useState('');
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(
    () =>
      new Set(
        index.groups
          .filter(
            (group) =>
              group.anchor.id === index.initial ||
              group.entries.some((item) => item.id === index.initial),
          )
          .map((group) => group.anchor.id),
      ),
  );
  const [searchClosed, setSearchClosed] = useState<ReadonlySet<string>>(
    new Set(),
  );
  const search = useRef<HTMLInputElement>(null);
  const treeScroll = useRef<HTMLDivElement>(null);
  const panelScroll = useRef<HTMLDivElement>(null);
  const searchOrigin = useRef<{
    selection?: string;
    expanded: ReadonlySet<string>;
    scrollTop: number;
  } | null>(null);
  const normalized = query.trim().toLowerCase();
  const target = selected ? index.targets.get(selected) : undefined;
  const group = index.groups.find((item) => item.server === target?.server);
  const matches = index.changes.filter(
    (item) =>
      !normalized ||
      item.server.name.toLowerCase().includes(normalized) ||
      item.tool?.name.toLowerCase().includes(normalized),
  );
  const position = matches.findIndex((item) => item.id === selected);

  function clearSearch() {
    const origin = searchOrigin.current;
    searchOrigin.current = null;
    if (origin) {
      setSelected(origin.selection);
      setExpanded(origin.expanded);
      requestAnimationFrame(() => {
        if (treeScroll.current) treeScroll.current.scrollTop = origin.scrollTop;
      });
    }
    setQuery('');
    setSearchClosed(new Set());
    search.current?.focus({ preventScroll: true });
  }

  function applyQuery(value: string) {
    if (!normalized && value.trim())
      searchOrigin.current = {
        selection: selected,
        expanded,
        scrollTop: treeScroll.current?.scrollTop ?? 0,
      };
    if (normalized && !value.trim()) return clearSearch();
    setQuery(value);
    setSearchClosed(new Set());
    if (treeScroll.current) treeScroll.current.scrollTop = 0;
  }

  function select(id: string) {
    const next = index.targets.get(id);
    if (!next) return;
    setSelected(id);
    if (panelScroll.current) panelScroll.current.scrollTop = 0;
    const parent = index.groups.find((g) => g.server === next.server);
    if (parent && parent.anchor !== next) {
      setExpanded((previous) => new Set(previous).add(parent.anchor.id));
      setSearchClosed((previous) => {
        const updated = new Set(previous);
        updated.delete(parent.anchor.id);
        return updated;
      });
    }
  }

  function step(direction: number) {
    const next =
      matches[
        position < 0 && direction < 0
          ? matches.length - 1
          : position + direction
      ];
    if (next) {
      select(next.id);
      announce(`Change ${matches.indexOf(next) + 1} of ${matches.length}.`);
    }
  }

  useEffect(() => {
    function shortcuts(event: KeyboardEvent) {
      const element = event.target as HTMLElement | null;
      if (
        event.metaKey ||
        event.ctrlKey ||
        event.altKey ||
        element?.closest('[role=dialog], [role=menu]')
      )
        return;
      if (event.key === 'Escape' && query) {
        event.preventDefault();
        clearSearch();
        return;
      }
      if (element?.closest('input, textarea, select, [contenteditable=true]'))
        return;
      switch (event.key.toLowerCase()) {
        case '/':
          event.preventDefault();
          search.current?.focus();
          break;
        case 'j':
          if (matches.length) {
            event.preventDefault();
            step(1);
          }
          break;
        case 'k':
          if (matches.length) {
            event.preventDefault();
            step(-1);
          }
          break;
      }
    }
    window.addEventListener('keydown', shortcuts);
    return () => window.removeEventListener('keydown', shortcuts);
  });

  const scopeWarning =
    report.before?.otherTopLevelSettings ||
    report.current?.otherTopLevelSettings ||
    report.before?.hasServerSection === false ||
    report.current?.hasServerSection === false;
  return (
    <>
      {report.discovery ? (
        <LocalReportBar discovery={report.discovery} openDemo={openDemo} />
      ) : (
        <ReportBar report={report} />
      )}
      {scopeWarning && (
        <p className="source-warning">
          Coverage is limited to the <code>{report.current?.section}</code>{' '}
          section in the selected files.
        </p>
      )}
      <div
        className="workspace"
        style={{ '--explorer-width': `${width}px` } as CSSProperties}
      >
        <Explorer
          groups={index.groups}
          sources={report.discovery?.sources}
          assistant={report.current?.assistant || 'Configuration'}
          comparison={!!report.before}
          changeCount={index.changes.length}
          selected={selected}
          expanded={expanded}
          searchClosed={searchClosed}
          filter={filter}
          query={query}
          input={search}
          scroll={treeScroll}
          onQuery={applyQuery}
          onClear={clearSearch}
          onFilter={setFilter}
          onToggle={(id) => {
            const toggle = (previous: ReadonlySet<string>) => {
              const updated = new Set(previous);
              if (updated.has(id)) updated.delete(id);
              else updated.add(id);
              return updated;
            };
            if (normalized) setSearchClosed(toggle);
            else setExpanded(toggle);
          }}
          onSelect={select}
        />
        <Resizer width={width} changeWidth={changeWidth} />
        <Tabs.Root
          value={view}
          onValueChange={(value) => {
            if (typeof value !== 'string') return;
            setView(value);
            if (panelScroll.current) panelScroll.current.scrollTop = 0;
          }}
          className="details"
        >
          <div className="workspace-toolbar">
            <TabsList aria-label="Workspace view">
              <Tab value="details">
                <GitCompare />
                {report.before ? 'Comparison' : 'Current settings'}
              </Tab>
              <Tab value="graph">
                <GitFork />
                Graph
              </Tab>
            </TabsList>
            {report.before && index.changes.length > 0 && (
              <div className="pager">
                {normalized && (
                  <span className="match-count">
                    {matches.length} of {index.changes.length} match search
                  </span>
                )}
                <Tip label="Previous change (K)">
                  <Button
                    onClick={() => step(-1)}
                    disabled={!matches.length || position === 0}
                  >
                    <ArrowLeft /> Previous
                  </Button>
                </Tip>
                <span className="position">
                  <span className="sr-only">Change </span>
                  {matches.length
                    ? `${position >= 0 ? position + 1 : '–'} of ${matches.length}`
                    : '0 matches'}
                </span>
                <Tip label="Next change (J)">
                  <Button
                    onClick={() => step(1)}
                    disabled={
                      !matches.length || position === matches.length - 1
                    }
                  >
                    Next <ArrowRight />
                  </Button>
                </Tip>
              </div>
            )}
          </div>
          <div ref={panelScroll} className="detail-scroll">
            <Tabs.Panel
              value="details"
              hidden={view !== 'details'}
              keepMounted
              className="view-panel"
            >
              {report.before && index.changes.length === 0 && (
                <p className="no-change-note">
                  No differences in the supported settings.
                </p>
              )}
              {target ? (
                <Evidence
                  key={target.id}
                  target={target}
                  report={report}
                  announce={announce}
                />
              ) : (
                <p className="empty-pane">
                  There are no declared MCP servers to inspect.
                </p>
              )}
            </Tabs.Panel>
            <Tabs.Panel
              value="graph"
              hidden={view !== 'graph'}
              className="view-panel"
            >
              {target && group ? (
                <Graph
                  group={group}
                  target={target}
                  comparison={!!report.before}
                  query={query}
                  onSelect={select}
                  onClear={clearSearch}
                  onReturn={() => {
                    setView('details');
                    requestAnimationFrame(() =>
                      document
                        .getElementById('selection-title')
                        ?.focus({ preventScroll: true }),
                    );
                  }}
                />
              ) : (
                <p className="empty-pane">
                  There is no declared server branch to display.
                </p>
              )}
            </Tabs.Panel>
          </div>
        </Tabs.Root>
      </div>
    </>
  );
}

export function App() {
  const [report, setReport] = useState<Review>();
  const [revision, setRevision] = useState(0);
  const [width, setWidth] = useState(306);
  const [message, setMessage] = useState('');
  const [error, setError] = useState(
    client ? '' : 'Session missing. Run zorki to open a local session.',
  );

  useEffect(() => {
    if (!client) return;
    const abort = new AbortController();
    client
      .initial({}, { signal: abort.signal })
      .then(setReport)
      .catch((reason) => {
        if (!abort.signal.aborted) setError(errorText(reason));
      });
    return () => abort.abort();
  }, []);

  function loadReport(next: Review) {
    setError('');
    setReport(next);
    setRevision((value) => value + 1);
    setMessage('Configuration loaded.');
  }

  return (
    <Tooltip.Provider delay={320}>
      <a className="skip-link" href="#workspace-main">
        Skip to workspace
      </a>
      <header className="appbar">
        <div className="wordmark">
          <span>
            <ScanLine aria-hidden="true" />
          </span>
          ZORKI
        </div>
        <div className="appbar-actions">
          <span className="local-label">
            <ShieldCheck aria-hidden="true" /> Local session
          </span>
          <ThemeControl />
          <OpenFiles formats={report?.formats ?? []} onLoad={loadReport} />
        </div>
      </header>
      <main id="workspace-main" tabIndex={-1}>
        {report && error && (
          <p className="source-warning" role="alert">
            {error}
          </p>
        )}
        {report ? (
          <Workspace
            key={revision}
            report={report}
            width={width}
            changeWidth={setWidth}
            announce={setMessage}
            openDemo={() => {
              void client
                ?.demo({})
                .then(loadReport, (reason) => setError(errorText(reason)));
            }}
          />
        ) : (
          <div className="startup" role={error ? 'alert' : 'status'}>
            <ArrowDownUp aria-hidden="true" />
            <p>{error || 'Opening your local report…'}</p>
          </div>
        )}
      </main>
      <div className="sr-only" role="status">
        {message}
      </div>
    </Tooltip.Provider>
  );
}
