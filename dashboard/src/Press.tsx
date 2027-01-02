import type { ButtonHTMLAttributes, ReactNode, Ref } from "react";

type Props = {
  onPress: () => void;
  isOff?: boolean;
  look?: "plain" | "main" | "text" | "danger";
  hold?: Ref<HTMLButtonElement>;
  children: ReactNode;
} & Pick<ButtonHTMLAttributes<HTMLButtonElement>, "aria-expanded" | "aria-label" | "disabled">;

const CLASS = { plain: "base-button", main: "base-button base-button-main", text: "text-button", danger: "base-button button-danger" };

export function Press({ isOff = false, onPress, look = "plain", hold, children, ...rest }: Props) {
  return (
    <button type="button" ref={hold} className={CLASS[look]} aria-disabled={isOff || undefined} onClick={isOff ? undefined : onPress} {...rest}>
      <span>{children}</span>
    </button>
  );
}
