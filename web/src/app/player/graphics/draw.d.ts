export type Layer = { id?: string; type: string; x: number; y: number; w: number; h: number; [more: string]: unknown }
export type Graphic = { kind: string; say?: string; layers: Layer[]; tall?: Layer[] }
export type Drawing = { root: HTMLElement; seek: (seconds: number) => void; play: (from?: number) => void; pause: () => void; tick: (now?: number) => void; remove: () => void }
export const CAPTION_LINE: number
export function captionLift(layers: Layer[]): number | null
export function drawGraphic(stage: HTMLElement, graphic: Graphic, opts?: { sec?: number; reduced?: boolean; captions?: boolean; resolve?: (src: string) => string }): Drawing
