import * as Popper from "@popperjs/core"

export interface PopoverOpts {
  when?: boolean
  placement?: Popper.Placement
  target?: Element | null
}
