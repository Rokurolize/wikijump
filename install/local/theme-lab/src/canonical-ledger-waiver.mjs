import {ACCEPTANCE_VIEWPORTS} from './acceptance-viewports.mjs';
import {canonicalJson,loadFaithfulDesignExemptions} from './faithful-design-exemptions.mjs';
import {observationKey} from './semantic-browser-acceptance.mjs';
import crypto from 'node:crypto';

const sha256hex=value=>crypto.createHash('sha256').update(value).digest('hex');

const WAIVER_ELIGIBLE_OVERFLOW_STATES=Object.freeze({settled:['page.normal','settled'],'responsive-shell':['page.normal','settled']});

export function viewportIdForWidth(width){
  return ACCEPTANCE_VIEWPORTS.find(row=>row.width===width)?.id??null;
}

export function loadCanonicalLedgerDocument(){
  return loadFaithfulDesignExemptions();
}

export function matchCanonicalContainmentWaivers(document,{packageName,themeCssSha256,themeSourceSha256,scenarioSha256,failures}){
  const waivers=[];
  for(const failure of failures??[]){
    if(failure?.kind!=='state')continue;
    const mapped=WAIVER_ELIGIBLE_OVERFLOW_STATES[failure.id];
    const viewport=mapped?viewportIdForWidth(failure.viewportWidth):null;
    if(!mapped||!viewport)continue;
    const {candidateOverflowPx,baselineOverflowPx}=failure;
    if(!Number.isInteger(candidateOverflowPx)||!Number.isInteger(baselineOverflowPx))continue;
    const key=observationKey({theme:packageName,browser_engine:failure.engine,viewport,surface:mapped[0],state:mapped[1]});
    const entry=(document?.entries??[]).find(candidate=>
      candidate?.instrument==='semantic_document_containment'&&
      candidate?.decision==='OD-T1'&&
      candidate?.package===packageName&&
      candidate?.match?.observation_key===key&&
      candidate?.match?.candidate_overflow_px===candidateOverflowPx&&
      candidate?.match?.baseline_overflow_px===baselineOverflowPx&&
      candidate?.candidate_source_sha256===themeSourceSha256&&
      candidate?.candidate_sha256===themeCssSha256);
    if(!entry)continue;
    const record={state:failure.id,engine:failure.engine,session_profile:failure.sessionProfile,viewport,entry_id:entry.id,
      candidate_overflow_px:candidateOverflowPx,baseline_overflow_px:baselineOverflowPx,package:packageName,scenario_sha256:scenarioSha256};
    waivers.push({...record,finding_sha256:sha256hex(canonicalJson(record))});
  }
  return waivers;
}
