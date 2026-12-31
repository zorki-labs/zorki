import { Toggle } from '@base-ui/react/toggle';
import { ToggleGroup } from '@base-ui/react/toggle-group';
import {
  AlertTriangle,
  ChevronDown,
  ChevronRight,
  Monitor,
  Server as ServerIcon,
  Wrench,
  X,
} from 'lucide-react';
import type { KeyboardEvent, RefObject } from 'react';
import { useCallback, useLayoutEffect, useState } from 'react';
import { Badge, Button, Kbd, SearchGroup } from './components/ui';
import type { LocalSource } from './gen/zorki_pb';
import type { Group, Target } from './view';
import { partial, statusOf, titleOf } from './view';

export type Filter = 'all' | 'changes';

export function branches(
  groups: Group[],
  query: string,
  filter: Filter,
  selected?: string,
) {
  return groups.flatMap((group) => {
    if (filter === 'changes' && !group.changes) return [];
    const serverMatch = group.server.name.toLowerCase().includes(query);
    const tools = group.entries.filter(
      (item) => serverMatch || item.tool?.name.toLowerCase().includes(query),
    );
    const entries = tools.filter(
      (item) =>
        filter === 'all' ||
        (group.anchor.change && !group.server.before) ||
        !group.server.current ||
        item.change ||
        item.id === selected,
    );
    if (!serverMatch && !entries.length) return [];
    return [{ ...group, entries }];
  });
}

export function searchCount(groups: Group[], query: string, filter: Filter) {
  const view = branches(groups, query, filter);
  return view.reduce(
    (sum, group) =>
      sum +
      Number(group.server.name.toLowerCase().includes(query)) +
      group.entries.filter((item) =>
        item.tool?.name.toLowerCase().includes(query),
      ).length,
    0,
  );
}

type Props = {
  groups: Group[];
  sources?: LocalSource[];
  assistant: string;
  comparison: boolean;
  changeCount: number;
  selected?: string;
  expanded: ReadonlySet<string>;
  searchClosed: ReadonlySet<string>;
  filter: Filter;
  query: string;
  input: RefObject<HTMLInputElement | null>;
  scroll: RefObject<HTMLDivElement | null>;
  onQuery: (value: string) => void;
  onClear: () => void;
  onFilter: (filter: Filter) => void;
  onToggle: (id: string) => void;
  onSelect: (id: string) => void;
};

export function Explorer(props: Props) {
  const query = props.query.trim().toLowerCase();
  const rows = branches(props.groups, query, props.filter, props.selected);
  const sections = props.sources
    ? props.sources.flatMap((source) => {
        const servers = rows.filter((group) => group.anchor.local === source);
        return servers.length ? [{ source, servers }] : [];
      })
    : [{ source: undefined, servers: rows }];
  const open = (id: string) =>
    query ? !props.searchClosed.has(id) : props.expanded.has(id);
  const visible = rows.flatMap((group) => [
    group.anchor,
    ...(open(group.anchor.id) ? group.entries : []),
  ]);
  const [roving, setRoving] = useState<string>();
  const focused =
    visible.find((item) => item.id === roving) ??
    visible.find((item) => item.id === props.selected) ??
    visible[0];
  const outside =
    query && props.filter === 'changes'
      ? searchCount(props.groups, query, 'all') -
        searchCount(props.groups, query, 'changes')
      : 0;
  const reveal = useCallback(
    (id?: string, focus = false) => {
      if (!id) return;
      const item = document.getElementById(`tree-${id}`);
      const pane = props.scroll.current;
      if (!item || !pane) return;
      if (focus) item.focus({ preventScroll: true });
      const rect = item.getBoundingClientRect();
      const frame = pane.getBoundingClientRect();
      if (rect.top < frame.top) pane.scrollTop += rect.top - frame.top;
      else if (rect.bottom > frame.bottom)
        pane.scrollTop += rect.bottom - frame.bottom;
    },
    [props.scroll],
  );

  useLayoutEffect(() => {
    reveal(props.selected);
  }, [props.selected, reveal]); // Search clearing restores scroll in the parent.

  function navigate(event: KeyboardEvent, target: Target, group: Group) {
    const index = visible.findIndex((item) => item.id === target.id);
    switch (event.key) {
      case 'ArrowDown':
        reveal(visible[index + 1]?.id, true);
        break;
      case 'ArrowUp':
        reveal(visible[index - 1]?.id, true);
        break;
      case 'Home':
        reveal(visible[0]?.id, true);
        break;
      case 'End':
        reveal(visible.at(-1)?.id, true);
        break;
      case 'ArrowRight':
        if (target === group.anchor && group.entries.length) {
          if (!open(target.id)) props.onToggle(target.id);
          else reveal(group.entries[0].id, true);
        }
        break;
      case 'ArrowLeft':
        if (target !== group.anchor) reveal(group.anchor.id, true);
        else if (group.entries.length && open(target.id))
          props.onToggle(target.id);
        break;
      case 'Enter':
      case ' ':
        props.onSelect(target.id);
        break;
      default:
        return;
    }
    event.preventDefault();
  }

  function item(target: Target, group: Group) {
    const parent = target === group.anchor;
    const expandable = parent && group.entries.length > 0;
    const expanded = expandable && open(target.id);
    const pending =
      parent && (partial(group.server.before) || partial(group.server.current));
    const status = statusOf(target, props.comparison);
    const showStatus = parent
      ? !!target.change || group.server.current?.enabled === false
      : !!target.change || !group.server.current;
    return (
      <div
        key={target.id}
        role="treeitem"
        id={`tree-${target.id}`}
        tabIndex={focused?.id === target.id ? 0 : -1}
        aria-selected={target.id === props.selected}
        aria-labelledby={`label-${target.id}`}
        aria-expanded={expandable ? expanded : undefined}
        aria-owns={expanded ? `group-${target.id}` : undefined}
        onFocus={() => setRoving(target.id)}
        onKeyDown={(event) => navigate(event, target, group)}
        onClick={(event) => {
          if (expandable && (event.target as Element).closest('[data-expand]'))
            props.onToggle(target.id);
          else props.onSelect(target.id);
          reveal(target.id, true);
        }}
      >
        <div
          id={`label-${target.id}`}
          className={parent ? 'tree-row' : 'tree-row tree-child'}
        >
          {parent && (
            <span
              className="tree-chevron"
              data-expand={expandable || undefined}
            >
              {expandable ? (
                expanded ? (
                  <ChevronDown />
                ) : (
                  <ChevronRight />
                )
              ) : null}
            </span>
          )}
          {parent ? (
            <ServerIcon aria-hidden="true" />
          ) : (
            <Wrench aria-hidden="true" />
          )}
          <span className="tree-name">
            <bdi>{titleOf(target)}</bdi>
          </span>
          {showStatus && (
            <span className={`tree-status tone-${status.tone}`}>
              <span>{status.sign} </span>
              {status.label}
            </span>
          )}
          {pending && (
            <AlertTriangle className="warning-icon" aria-hidden="true" />
          )}
          {parent && props.comparison && group.changes > 0 && (
            <span className="tree-count">
              {group.changes}
              <span className="sr-only">
                {' '}
                {group.changes === 1 ? 'change' : 'changes'}
              </span>
            </span>
          )}
          {pending && <span className="sr-only">Partial analysis</span>}
        </div>
      </div>
    );
  }

  return (
    <aside className="explorer" id="explorer" aria-labelledby="explorer-title">
      <div className="explorer-header">
        <h2 id="explorer-title">Explorer</h2>
        <SearchGroup
          inputRef={props.input}
          input={{
            value: props.query,
            placeholder: 'Search servers and tools…',
            'aria-label': 'Search servers and tools',
            onChange: (event) => props.onQuery(event.target.value),
            onKeyDown: (event) => {
              if (event.key !== 'ArrowDown' && event.key !== 'Enter') return;
              const match =
                visible.find(
                  (target) => titleOf(target).toLowerCase() === query,
                ) ??
                visible.find((target) =>
                  titleOf(target).toLowerCase().includes(query),
                ) ??
                visible[0];
              if (!match) return;
              event.preventDefault();
              if (event.key === 'Enter') props.onSelect(match.id);
              reveal(match.id, true);
            },
          }}
        >
          {props.query ? (
            <Button
              variant="ghost"
              size="icon"
              aria-label="Clear search"
              onClick={props.onClear}
            >
              <X />
            </Button>
          ) : (
            <Kbd aria-hidden="true">/</Kbd>
          )}
        </SearchGroup>
        {props.comparison && (
          <ToggleGroup
            className="tabs-list"
            value={[props.filter]}
            onValueChange={([next]) => {
              if (next === 'all' || next === 'changes') props.onFilter(next);
            }}
            aria-label="Explorer filter"
          >
            <Toggle className="tab" value="all">
              All
            </Toggle>
            <Toggle className="tab" value="changes">
              Changes ({props.changeCount})
            </Toggle>
          </ToggleGroup>
        )}
        {outside > 0 && (
          <div className="outside-search">
            <p>
              {outside} {outside === 1 ? 'match' : 'matches'} outside Changes.
            </p>
            <Button variant="ghost" onClick={() => props.onFilter('all')}>
              Search All
            </Button>
          </div>
        )}
      </div>
      <div className="explorer-root">
        <Monitor aria-hidden="true" />
        <strong>{props.sources ? 'Local sources' : props.assistant}</strong>
        <span>
          {rows.length}{' '}
          {query ? 'matching ' : props.filter === 'changes' ? 'changed ' : ''}
          {rows.length === 1 ? 'server' : 'servers'}
        </span>
      </div>
      <div ref={props.scroll} className="tree-scroll">
        {rows.length ? (
          <div
            role="tree"
            aria-label="MCP servers and tool rules"
            className={rows.length > 50 ? 'tree large-tree' : 'tree'}
          >
            {sections.map(({ source, servers }) => (
              // biome-ignore lint/a11y/useSemanticElements: The ARIA tree groups rows by their configuration source.
              <div
                key={source?.location ?? 'selected'}
                role="group"
                aria-label={
                  source
                    ? `${source.assistant} ${source.location}`
                    : props.assistant
                }
              >
                {source && (
                  <div
                    className="explorer-root local-branch"
                    aria-hidden="true"
                  >
                    <strong>{source.assistant}</strong>
                    <code>{source.location}</code>
                  </div>
                )}
                {servers.map((group) => (
                  <div key={group.anchor.id} role="presentation">
                    {item(group.anchor, group)}
                    {group.entries.length > 0 && open(group.anchor.id) && (
                      // biome-ignore lint/a11y/useSemanticElements: ARIA tree child group, owned by its treeitem.
                      <div role="group" id={`group-${group.anchor.id}`}>
                        {group.entries.map((entry) => item(entry, group))}
                      </div>
                    )}
                  </div>
                ))}
              </div>
            ))}
          </div>
        ) : (
          <div className="tree-empty">
            <Badge>
              {query
                ? 'No results'
                : props.filter === 'changes'
                  ? 'No changes'
                  : 'No servers'}
            </Badge>
            <p>
              {query
                ? 'Try another name or clear the search.'
                : props.filter === 'changes'
                  ? 'The supported settings match in both files.'
                  : 'This snapshot has no declared MCP servers.'}
            </p>
            {query ? (
              <Button variant="ghost" onClick={props.onClear}>
                Clear search
              </Button>
            ) : (
              props.filter === 'changes' && (
                <Button variant="ghost" onClick={() => props.onFilter('all')}>
                  Show all
                </Button>
              )
            )}
          </div>
        )}
      </div>
      <div className="explorer-footer">
        <Kbd>↑</Kbd>
        <Kbd>↓</Kbd>
        <span>Navigate</span>
        <Kbd>↵</Kbd>
        <span>Select</span>
      </div>
    </aside>
  );
}
