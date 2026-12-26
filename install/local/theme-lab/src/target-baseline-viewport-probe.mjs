import {applyStylesheet,collectViewportOverflow} from './browser-lab.mjs';

export async function measureTargetBaselineViewportOverflow({page,styleId,effectiveCss,viewports}){
  await applyStylesheet(page,'',styleId);
  let baseline;
  try{
    baseline=await collectViewportOverflow(page,viewports);
  }finally{
    await applyStylesheet(page,effectiveCss,styleId);
  }
  const candidate=await collectViewportOverflow(page,viewports);
  return {baseline,candidate};
}
