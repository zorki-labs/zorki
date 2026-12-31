import {
  ArrowRight,
  Monitor,
  Server as ServerIcon,
  Wrench,
} from 'lucide-react';
import { useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Badge, Button } from './components/ui';
import { Coverage, SelectionHeading } from './evidence';
import type { Group, Target } from './view';
import { statusOf, titleOf, transportOf } from './view';

export function Graph({
  group,
  target,
  comparison,
  query,
  onSelect,
  onClear,
  onReturn,
}: {
  group: Group;
  target: Target;
  comparison: boolean;
  query: string;
  onSelect: (id: string) => void;
  onClear: () => void;
  onReturn: () => void;
}) {
  const panel = useRef<HTMLDivElement>(null);
  const [lines, setLines] = useState<
    { id: string; path: string; selected: boolean; removed: boolean }[]
  >([]);
  const normalized = query.trim().toLowerCase();
  const tools = useMemo(
    () => group.entries.filter((item) => item.tool),
    [group.entries],
  );
  const visible = useMemo(
    () =>
      tools.filter(
        (item) =>
          !normalized ||
          group.server.name.toLowerCase().includes(normalized) ||
          item === target ||
          item.tool?.name.toLowerCase().includes(normalized),
      ),
    [tools, normalized, group.server.name, target],
  );
  const hidden = tools.length - visible.length;

  useLayoutEffect(() => {
    const field = panel.current;
    if (!field) return;
    const draw = () => {
      const area = field.getBoundingClientRect();
      const root = field
        .querySelector('[data-node=root]')
        ?.getBoundingClientRect();
      const server = field
        .querySelector('[data-node=server]')
        ?.getBoundingClientRect();
      if (!root || !server || !area.width) return;
      function line(
        id: string,
        from: DOMRect,
        to: DOMRect,
        selected: boolean,
        removed: boolean,
      ) {
        const x1 = from.right - area.left,
          y1 = from.top + from.height / 2 - area.top;
        const x2 = to.left - area.left - 2,
          y2 = to.top + to.height / 2 - area.top;
        const curve = (x2 - x1) / 2;
        return {
          id,
          path: `M${x1} ${y1} C${x1 + curve} ${y1} ${x2 - curve} ${y2} ${x2} ${y2}`,
          selected,
          removed,
        };
      }
      const paths = [line('server', root, server, true, !group.server.current)];
      const nodes =
        field.querySelectorAll<HTMLButtonElement>('[data-tool-node]');
      for (const [index, node] of nodes.entries()) {
        const tool = visible[index];
        if (tool)
          paths.push(
            line(
              tool.id,
              server,
              node.getBoundingClientRect(),
              tool.id === target.id,
              !tool.tool?.current,
            ),
          );
      }
      setLines(
        paths.sort(
          (first, second) => Number(first.selected) - Number(second.selected),
        ),
      );
    };
    const observer = new ResizeObserver(draw);
    observer.observe(field);
    draw();
    return () => observer.disconnect();
  }, [group.server.current, target.id, visible]);

  function node(item: Target, isServer: boolean) {
    const status = statusOf(item, comparison);
    const beforeOnly = isServer ? !item.server.current : !item.tool?.current;
    const state = beforeOnly ? 'Before only' : status.label;
    return (
      <Button
        key={item.id}
        className="branch-node"
        data-node={isServer ? 'server' : undefined}
        data-tool-node={isServer ? undefined : item.id}
        data-before-only={beforeOnly || undefined}
        aria-pressed={target.id === item.id}
        onClick={() => onSelect(item.id)}
      >
        {isServer ? (
          <ServerIcon aria-hidden="true" />
        ) : (
          <Wrench aria-hidden="true" />
        )}
        <span className="branch-name">
          <bdi>{titleOf(item)}</bdi>
          {isServer && (
            <small>
              {transportOf(item.server.current ?? item.server.before)}
            </small>
          )}
        </span>
        {(beforeOnly || item.change) && (
          <Badge tone={status.tone}>
            <span aria-hidden="true">{status.sign}</span>
            {state}
          </Badge>
        )}
      </Button>
    );
  }

  return (
    <article className="detail-content">
      <SelectionHeading
        target={target}
        comparison={comparison}
        id="graph-selection-title"
      />
      <Coverage target={target} comparison={comparison} />
      {hidden > 0 && (
        <div className="graph-notice">
          <span>
            {hidden} neighboring {hidden === 1 ? 'rule hidden' : 'rules hidden'}{' '}
            by search.
          </span>
          <Button variant="ghost" onClick={onClear}>
            Clear search
          </Button>
        </div>
      )}
      <div className="branch-frame">
        <div className="branch-columns">
          <span>Assistant</span>
          <span>MCP server</span>
          <span>Tool rules</span>
        </div>
        <div className="branch-field" ref={panel}>
          <svg className="branch-lines" aria-hidden="true">
            <defs>
              <marker
                id="branch-arrow"
                viewBox="0 0 6 6"
                refX="5"
                refY="3"
                markerWidth="5"
                markerHeight="5"
                orient="auto-start-reverse"
              >
                <path d="M0 0 6 3 0 6Z" fill="context-stroke" />
              </marker>
            </defs>
            {lines.map((edge) => (
              <path
                key={edge.id}
                d={edge.path}
                markerEnd="url(#branch-arrow)"
                data-active={edge.selected || undefined}
                data-removed={edge.removed || undefined}
              />
            ))}
          </svg>
          <div className="branch-layout">
            <div className="branch-root" data-node="root">
              <Monitor aria-hidden="true" /> {target.assistant}
            </div>
            {node(group.anchor, true)}
            <div className="branch-tools">
              {visible.length ? (
                visible.map((item) => node(item, false))
              ) : (
                <p>No named rules in this branch.</p>
              )}
            </div>
          </div>
        </div>
      </div>
      <div className="graph-notice">
        <span>
          {visible.length} of {tools.length} rules shown
        </span>
        <Button variant="ghost" onClick={onReturn}>
          {comparison ? 'View comparison' : 'View current settings'}{' '}
          <ArrowRight />
        </Button>
      </div>
    </article>
  );
}
