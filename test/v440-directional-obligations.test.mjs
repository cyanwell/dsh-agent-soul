import test from 'node:test';
import assert from 'node:assert/strict';
import {compileAnswerInheritance,evaluateAnswerInheritance,scoreQueryCoverage} from '../src/memory/echo-information-inheritance.mjs';
import {reviewDelivery, inspectExcerpt, explainDeliveryGap} from '../src/memory/echo-answer-chain.mjs';

const pairs=[
  ['What changes let painters use pastels instead of oils?','Light made them use pastels instead of oils.','Light made them use oils instead of pastels.'],
  ['When was East Dock built?','East Dock was built by River Yard in 2010.','River Yard was built by East Dock in 2010.'],
  ['What was not accepted at the concert?','Cash was not accepted at the concert.','Cash was accepted at the concert.'],
  ['Which entrances are always open?','Every entrance is open all day.','Some entrances are open on weekdays.'],
  ['Which platform is on the west side?','The west platform serves trams.','The east platform serves trams.'],
  ['Which hall received more light?','Hall A received more light.','Hall A received less light.'],
  ['Which item did the committee reject?','The committee rejected plan C.','The committee approved plan C.'],
  ['Which folder took 40 minutes to copy?','It took 40 minutes to copy the archive.','It took 14 minutes to copy the archive.'],
  ['Which site had 1/25 of the samples?','The lab held 1/25 of the samples.','The lab held 1/52 of the samples.'],
  ['Which venue was modernized in the 18th century?','Port Hall was modernized in 1742.','Port Hall was modernized in 1608.'],
  ['Who illustrated “Silver Harbor”?','Dana illustrated “Silver Harbor”.','Dana illustrated “Green Valley”.'],
  ['When was the studio founded?','The studio was established in 2008.','The studio was closed in 2008.'],
  ['When did the council approve the project?','The city council approved the project in 2018.','In 2018 a project would require council approval.'],
  ['What was Varela’s given name?','Ina Varela managed the exhibition.','The exhibition was managed by Varela.'],
  ['Which exhibit is the oldest in the collection?','The oldest exhibit is a vase.','The vase is one of the oldest exhibits.'],
  ['哪个入口禁止车辆通行？','北门禁止车辆通行。','北门允许车辆通行。'],
  ['哪个小组在西侧集合？','西侧是制作组的集合点。','东侧是制作组的集合点。'],
  ['展览馆何时成立？','展览馆于2015年创办。','展览馆于2015年关闭。'],
  ['哪份档案的存续时间是45分钟？','第一份档案保存了45分钟。','第一份档案保存了15分钟。'],
  ['全体代表在哪个会场集合？','全体代表在东厅集合。','部分代表在东厅集合。'],
];
test('a minimal relation change can block a body without changing the topical retrieval score',()=>{
  for(const [q,ok,wrong] of pairs){
    const check=compileAnswerInheritance(q);
    assert.equal(check.inspect(ok).state,'defer',q+' / '+ok);
    assert.equal(check.inspect(wrong).state,'reopen',q+' / '+wrong);
    const verdict=evaluateAnswerInheritance(q,wrong);
    assert.equal(verdict.eligibleMass,0);
    assert.deepEqual(verdict.topic,scoreQueryCoverage(q,wrong));
  }
});
test('preserve exact source pairs, candidate order and scores even when an automatic excerpt is withheld',()=>{
  const items=[{ptr:'log:share#seq=1',sourceId:'left',score:.99,snippet:'The studio was closed in 2008.'},
               {ptr:'log:share#seq=1',sourceId:'right',score:.4,snippet:'The studio started in 2007.'}];
  const input=structuredClone(items);
  const retained=reviewDelivery('When was the studio founded?',items);
  assert.equal(retained.items[0].answerCaution,'event');
  assert.equal(retained.items[0].snippet,input[0].snippet);
  assert.equal(retained.report.held,0);
  const r=reviewDelivery('When was the studio founded?',items,{answerGuard:'experimental'});
  assert.deepEqual(items,input);
  assert.equal(r.items[0].hintOnly,true);
  assert.equal(r.items[0].snippet,undefined);
  assert.equal(r.items[1].snippet,items[1].snippet);
  assert.equal(r.report.held,1);
  assert.match(explainDeliveryGap(r.report),/原件/);
  for(const key of ['ptr','sourceId','score'])assert.deepEqual(r.items.map(x=>x[key]),items.map(x=>x[key]));
});
test('inquiry about contrary statements, bare dates and quoted sources remain inspectable',()=>{
  for(const [q,text]of[
    ['Did the center open in 2019?','No, it opened in 2018.'],
    ['Please verify which plans failed.','We completed the pilot.'],
    ['When did the tram line open?','In 2011.'],
    ['Which group wanted the extension?','The timetable has not yet been decided.'],
    ['请帮忙核实，哪组的提醒没有发出？','北组发出了提醒。'],
    ['保留原话，哪次没有签名？','第一次有人签名。'],
    ['What did the IT group release?','The Information Technology group released an editor.'],
    ['Which buildings date to the fifth century?','The court was built in the fifth century.'],
    ['Which record is from 2020?','The record covers 2018–2022.'],
    ['Which doors do not open?','All doors except the east one open.'],
    ['Which release was considered a failure?','The trial failed.'],
  ])assert.equal(compileAnswerInheritance(q).inspect(text).state,'defer',q);
  assert.equal(inspectExcerpt('When was this bridge built?','The bridge was destroyed in 2015.',220).state,'advisory');
});

test('measurements are exact rational values in a dimension, not stray numerals',()=>{
  const trials=[
    ['Which reel lasts 1 hour?', 'The reel lasts 60 minutes.', 'The reel lasts 1 minute.'],
    ['Which task ran for 60 minutes?', 'Job A ran for an hour, job B ran for 2 minutes.', 'Job A ran for 60 seconds.'],
    ['Which show ran for one hour?', 'It ran for 3600 seconds.', 'It ran for 1 second.'],
    ['哪条路线全长1.5公里？', '北线全长1500米。','北线全长1.5米。'],
    ['哪次测试用了45分钟？', '测试耗时2700秒。','第45次测试用了30分钟。'],
    ['Which sample weighed 0.3 kg?', 'Batch B weighed 300 grams.', 'Batch B weighed 0.3 grams.'],
    ['Which panel got 2/5 of the votes?', 'Panel C got 4/10 of the votes.', 'Panel C got 2/9 of the votes.'],
    ['Which journey took 90 minutes?', 'The ferry took 1 hour and 30 minutes.', 'The ferry took 90 hours.'],
    ['哪次持续1小时？','第一轮持续了60分钟，第二轮持续了10分钟。','第一轮持续了1分钟。'],
  ];
  for(const [q,ok,wrong] of trials){
    const demand=compileAnswerInheritance(q);
    assert.equal(demand.inspect(ok).state,'defer',q+' / '+ok);
    assert.equal(demand.inspect(wrong).state,'reopen',q+' / '+wrong);
  }
  for(const [q,e] of [
    ['Which journey took less than 5 hours?', 'The ferry took 30 minutes.'],
    ['Which tasks took 10 to 15 minutes?', 'The scan took 13 minutes.'],
    ['Which task ran for around 1 hour?', 'Job A needed 61 minutes.'],
    ['Which airport is 1 hour away?', 'The airport is 5 km away.'],
    ['Which trip lasted 2 days?', 'The ferry took two days.'],
    ['哪次作业耗时约45分钟？','第二次持续了46分钟。'],
  ])assert.equal(compileAnswerInheritance(q).inspect(e).state,'defer',q);
});

test('a second independent clause cannot supply the missing sign, edge, or name',()=>{
  for(const [q,ok,wrong] of [
    ['Which routes did not open?', 'The northern routes did not open. Fares rose.', 'The northern routes opened. Fares did not rise.'],
    ['哪条线路未能开通？', '东线未能开通。西线通车了。', '东线开通了。西线尚未调价。'],
    ['When was Orchard Hall established?', 'Orchard Hall was set up in 2017.', 'Orchard Hall was founded by Lin. The neighboring theater opened in 2017.'],
    ['When did City Library close?', 'City Library closed in 2007.', 'City Library closed. Its replacement was launched in 2007.'],
    ['Who won the Green Harbor prize?', 'Kai won the Green Harbor prize.', 'Kai won the Green Lake prize. Qi won the Blue Harbor prize.'],
    ['What moved from Red Mill to River Bay?', 'A train moved from Red Mill to River Bay.', 'A train moved from River Bay to Red Mill.'],
    ['Who moved coal dust instead of red clay?', 'Kai took coal dust instead of red clay.', 'Kai took red clay instead of coal dust.'],
    ['谁从东门前往西门？','我从东门前往西门。','我从西门前往东门。'],
    ['哪个流程先审核再发布？','甲流程先审核再发布。','乙流程先发布再审核。'],
  ]){
    const demand=compileAnswerInheritance(q);
    assert.equal(demand.inspect(ok).state,'defer',q+' / '+ok);
    assert.equal(demand.inspect(wrong).state,'reopen',q+' / '+wrong);
  }
  for(const [q,e] of [
    ['What colors did not fade?', 'All colors except indigo faded.'],
    ['Who was not only a pilot but an artist?', 'Maya was a pilot and an artist.'],
    ['When was City Library founded?', 'City Library dates back to 1848.'],
    ['When was the museum established?', 'The museum was founded by Li. It happened in 1984.'],
    ['When did the season begin?', 'The season kicked off in 2017.'],
    ['Who was nominated by River Coast University?', 'River Coast University (RCU) nominated San.'],
    ['Which stores did not open?', 'Store A opened. Store B stayed closed.'],
    ['Which group has never closed?', 'The shop is open around the clock.'],
    ['Which ramp is open to the public?', 'The ramp is on the east side. It is open to all.'],
    ['What was previously restricted?', 'Formerly the tram was available only for employees.'],
    ['哪个入口没有关闭？','西门一直保持开放。'],
  ])assert.equal(compileAnswerInheritance(q).inspect(e).state,'defer',q+' / '+e);
});

test('the event must be asserted at the requested stage, not merely planned',()=>{
  for(const [q,asserted,planned] of [
    ['When did the gallery open?','The gallery opened in 2015.','The gallery was scheduled to open in 2015.'],
    ['海洋馆何时开业？','海洋馆在2019年正式开业。','海洋馆预计于2019年开业。'],
    ['When was the draft approved?','The draft was approved in 2012.','In 2012 the draft would be approved if a majority voted in favor.'],
  ]){
    const check=compileAnswerInheritance(q);
    assert.equal(check.inspect(asserted).state,'defer',q);
    assert.equal(check.inspect(planned).state,'reopen',q);
  }
  for(const [q,e] of [
    ['When was the gallery scheduled to open?', 'The gallery was scheduled to open in 2015.'],
    ['When did the gallery open?', 'It was scheduled to open in January. The gallery opened in April.'],
    ['When was the council decision approved?', 'In 2012 the council gave the green light.'],
    ['When was the gallery opened?', '2015 saw its first visitors.'],
    ['What did not change?', 'The original mural remained unchanged.'],
    ['海洋馆预计何时开业？','海洋馆预计于2019年开业。'],
    ['海洋馆何时开业？','海洋馆原计划于2019年开业。最后在2021年开业。'],
  ])assert.equal(compileAnswerInheritance(q).inspect(e).state,'defer',q);
});

test('abbreviations, alternate wording, negated permissions and literal lookup',()=>{
  for(const [q,ok,wrong] of [
    ['Which team maintains the AXP archive?', 'The Archive Exchange Project (AXP) archive is assigned to A.', 'The APX archive is assigned to A.'],
    ['哪种流程不支持退款？','会员流程不支持退款。','会员流程支持退款。'],
    ['Which stop takes ½ hour to reach?', 'It takes 30 minutes to reach Park.', 'It takes 45 minutes to reach Park.'],
  ]){
    const check=compileAnswerInheritance(q);
    assert.equal(check.inspect(ok).state,'defer',q);
    assert.equal(check.inspect(wrong).state,'reopen',q);
    assert.equal(compileAnswerInheritance(q,{enabled:false}).inspect(wrong).state,'defer');
  }
  const example='City Library was closed in 1999.';
  assert.equal(reviewDelivery('When was City Library established?',[{ptr:'p',snippet:example}],{verifyPremise:false}).items[0].snippet,example);
  assert.equal(compileAnswerInheritance('Which projects did AXP support?').inspect('The Archive Xylophone Program funded the NPR pilots.').state,'defer');
});
