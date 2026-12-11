import type { Component } from "svelte"

export interface ShowcasePropDoc {
  name: string
  type: string
  defaultValue?: string
  description?: string
  required: boolean
}

export interface ShowcaseEventDoc {
  name: string
  detail?: string
  description?: string
}

export interface ShowcaseSlotDoc {
  name: string
  description?: string
}

export interface ShowcaseMetadata {
  name: string
  description?: string
  props: ShowcasePropDoc[]
  events: ShowcaseEventDoc[]
  slots: ShowcaseSlotDoc[]
}

export interface ShowcaseComponentResolved {
  component: Component<Record<string, unknown>>
  docs: ShowcaseMetadata
}

export type ShowcaseComponent =
  | ShowcaseComponentResolved
  | Promise<ShowcaseComponentResolved>
