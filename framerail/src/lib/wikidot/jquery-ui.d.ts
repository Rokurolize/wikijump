declare module "jquery" {
  export interface WikidotDatepickerInstance {
    input: { 0: HTMLInputElement }
  }

  export interface WikidotDatepickerSelection {
    datepicker(method: "destroy"): void
    datepicker(method: "getDate"): Date | null
    datepicker(method: "setDate", date: Date): void
    datepicker(options: object): void
  }

  export interface WikidotJquery {
    (element: HTMLInputElement): WikidotDatepickerSelection
  }

  export type WikidotDatepickerGlobal = typeof globalThis & { jQuery: WikidotJquery }

  const jquery: WikidotJquery
  export default jquery
}

declare module "jquery-ui/ui/keycode"
declare module "jquery-ui/ui/version"
declare module "jquery-ui/ui/widgets/datepicker"
