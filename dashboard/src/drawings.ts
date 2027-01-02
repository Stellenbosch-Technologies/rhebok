import { drawings } from "./base/lines/lines.mjs";
import rhebok from "./base/products/rhebok/drawings.mjs";

const figures = import.meta.glob<string>("./base/products/rhebok/figures/*", { eager: true, query: "?url", import: "default" });

export const draw = drawings([rhebok], (file: string) => figures[`./base/products/rhebok/figures/${file}`]);

export const EMPTY = { __html: draw.empty("rhebok") };

export const inside = (element: string) => element.slice(element.indexOf(">") + 1, element.lastIndexOf("<"));
