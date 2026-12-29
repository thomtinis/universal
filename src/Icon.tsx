import { Dynamic } from "solid-js/web";
import { pageIcons, toolIcon } from "./icons";

export function PageIcon(props: { name: string; size?: number }) {
  return <Dynamic component={pageIcons[props.name]} size={props.size ?? 18} aria-hidden="true" />;
}

export function ToolBadge(props: { id: string; category: string; large?: boolean }) {
  return (
    <span class="badge" classList={{ large: props.large }} data-category={props.category} aria-hidden="true">
      <Dynamic component={toolIcon(props.id, props.category)} size={props.large ? 24 : 20} aria-hidden="true" />
    </span>
  );
}
