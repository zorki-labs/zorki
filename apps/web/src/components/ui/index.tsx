import { Button as ButtonPrimitive } from '@base-ui/react/button';
import { mergeProps } from '@base-ui/react/merge-props';
import { Tabs } from '@base-ui/react/tabs';
import { Tooltip } from '@base-ui/react/tooltip';
import { useRender } from '@base-ui/react/use-render';
import { cva, type VariantProps } from 'class-variance-authority';
import { ChevronRight, Search } from 'lucide-react';
import type { ComponentProps, ReactElement, ReactNode, Ref } from 'react';

const buttonVariants = cva(
  'button inline-flex min-w-0 items-center justify-center gap-1.5',
  {
    variants: {
      variant: {
        primary: 'button-primary',
        outline: 'button-outline',
        ghost: 'button-ghost',
      },
      size: { sm: 'button-sm', icon: 'button-icon' },
    },
    defaultVariants: { variant: 'outline', size: 'sm' },
  },
);

export function Button({
  className,
  variant,
  size,
  ...props
}: ButtonPrimitive.Props & VariantProps<typeof buttonVariants>) {
  return (
    <ButtonPrimitive
      data-slot="button"
      className={buttonVariants({ variant, size, className })}
      {...props}
    />
  );
}

// ReUI Base Badge, adapted from the MIT registry at 34c839c.
const badgeVariants = cva('badge inline-flex shrink-0 items-center gap-1', {
  variants: {
    tone: {
      added: 'tone-added',
      removed: 'tone-removed',
      warning: 'tone-warning',
      neutral: 'tone-neutral',
    },
  },
  defaultVariants: { tone: 'neutral' },
});

export type Tone = NonNullable<VariantProps<typeof badgeVariants>['tone']>;

export function Badge({
  className,
  tone,
  render,
  ...props
}: useRender.ComponentProps<'span'> & VariantProps<typeof badgeVariants>) {
  const defaults = {
    'data-slot': 'badge',
    className: badgeVariants({ tone, className }),
  };
  return useRender({
    defaultTagName: 'span',
    render,
    props: mergeProps<'span'>(defaults, props),
  });
}

export function TabsList({ className, ...props }: Tabs.List.Props) {
  return (
    <Tabs.List
      data-slot="tabs-list"
      className={`tabs-list ${className ?? ''}`}
      {...props}
    />
  );
}

export function Tab(props: Tabs.Tab.Props) {
  return <Tabs.Tab data-slot="tabs-trigger" className="tab" {...props} />;
}

export function Tip({
  label,
  children,
}: {
  label: string;
  children: ReactElement;
}) {
  return (
    <Tooltip.Root>
      <Tooltip.Trigger render={children} />
      <Tooltip.Portal>
        <Tooltip.Positioner sideOffset={6} className="tooltip-positioner">
          <Tooltip.Popup className="tooltip-popup">{label}</Tooltip.Popup>
        </Tooltip.Positioner>
      </Tooltip.Portal>
    </Tooltip.Root>
  );
}

export function Kbd(props: ComponentProps<'kbd'>) {
  return <kbd className="kbd" data-slot="kbd" {...props} />;
}

export function SearchGroup({
  children,
  input,
  inputRef,
}: {
  children?: ReactNode;
  input: ComponentProps<'input'>;
  inputRef: Ref<HTMLInputElement>;
}) {
  return (
    <div data-slot="input-group" className="input-group">
      <Search aria-hidden="true" />
      <input
        data-slot="input-group-input"
        type="search"
        autoComplete="off"
        spellCheck={false}
        ref={inputRef}
        {...input}
      />
      {children}
    </div>
  );
}

export function Breadcrumb({ segments }: { segments: string[] }) {
  return (
    <nav aria-label="Configuration path" data-slot="breadcrumb">
      <ol className="breadcrumb">
        {segments.map((segment, index) => (
          <li key={index === 0 ? 'assistant' : index === 1 ? 'server' : 'rule'}>
            {index > 0 && <ChevronRight aria-hidden="true" />}
            <bdi>{segment}</bdi>
          </li>
        ))}
      </ol>
    </nav>
  );
}

export function Table({
  children,
  caption,
}: {
  children: ReactNode;
  caption: string;
}) {
  return (
    <table data-slot="table" className="evidence-table">
      <caption className="sr-only">{caption}</caption>
      {children}
    </table>
  );
}
