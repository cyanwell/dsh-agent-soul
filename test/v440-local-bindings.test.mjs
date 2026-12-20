import test from 'node:test';
import assert from 'node:assert/strict';
import {compileAnswerInheritance} from '../src/memory/echo-information-inheritance.mjs';

function paired(items) {
  for (const [q,ok,gap] of items) {
    const check=compileAnswerInheritance(q);
    const a=check.inspect(ok);
    assert.equal(a.state,'defer',q+' / '+ok+' / '+a.reason);
    if(gap)assert.equal(check.inspect(gap).state,'reopen',q+' / '+gap);
  }
}

test('every local date interpretation must be excluded before withholding',()=>paired([
  ['When was the exhibition founded?', 'The artist was born in 1980. Its first visitors came in 2010.', 'The exhibition closed in 2010.'],
  ['When was the town established?', 'Town elections take place each fall. The earliest records date to 1860.', 'The town was destroyed in 1860.'],
  ['When did the company close?', 'The company was founded in 2000. Its last day was in 2021.', 'The company was founded in 2000.'],
  ['When did the archive close?', 'Last day: 2008. It was acquired in 2009.', 'The archive opened in 2008.'],
  ['When did the station open?', 'A memorial was built in 2010. 2014 saw the first train.', 'The station closed in 2014.'],
  ['When did the vote pass?', 'In 2011 the ballot got a majority. The mayor announced this later.', 'The vote was scheduled to be approved in 2011.'],
  ['When did the studio open?', 'May I share a release? It first welcomed guests in 2012.'],
  ['When was the draft published?', 'It was the first issue of 2011.'],
  ['博物馆何时开业？','建造者出生于1990年。2015年首次迎客。','博物馆在2015年正式关闭。'],
  ['工厂是什么时候建成的？','最后一块砖是在2016年砌上的。随后就停产了。'],
  ['小船何时出发？','小船于6月1日启程，6月3日抵达。','小船于6月3日抵达。'],
]));

test('the same asserted verb carries a sign, unrelated or double negation is not imported',()=>paired([
  ['Which report did the committee approve?', 'The committee approved file A. They did not publish it.', 'The committee did not approve file A.'],
  ['What did the committee publish?', 'The committee did not approve the report. It published the minutes.', 'The committee never published the report.'],
  ['Which folder was copied?', 'Folder X was not only copied but archived.', 'Folder X was not copied.'],
  ['Which records were removed?', 'None were moved. The latest record was removed.', 'The latest record was never removed.'],
  ['Who agreed to the new dates?', 'Ada agreed to the new dates.', 'Ada did not agree to the new dates.'],
  ['Which teams rejected the bid?', 'Team A rejected the bid, Team B did not reject it.', 'No team rejected the bid.'],
  ['谁签署了协议？','档案馆签署了协议，并未公开。','档案馆没有签署协议。'],
  ['哪条线路开通了？','东线开通了，西线没有开通。','东线未能开通。'],
  ['哪个方案获批？','甲方案已经获批。','甲方案尚未获批。'],
  ['哪种材料通过了审核？','纸本通过了审核，电子文本并未通过。','纸本没有通过审核。'],
  ['What do the artists paint?', 'They paint works that do not fade.'],
  ['What can run without batteries?', 'The radio runs without batteries.'],
  ['Were the plans approved?', 'They were not approved.'],
  ['What did the manager say about approval?', 'She did not approve it.'],
]));

test('exclusive order and amount constraints use intervals and fractions, including equivalent units',()=>paired([
  ['Who joined before 2010?', 'Lin joined in 2008.', 'Lin joined in 2011.'],
  ['Who joined after 2010?', 'Jo joined in 2011.', 'Jo joined in 2008.'],
  ['Which club formed during the 1980s?', 'The club formed in 1984.', 'The club formed in 1978.'],
  ['Which tournament took place between 2008 and 2011?', 'The cup took place in 2010.', 'The cup took place in 2018.'],
  ['Which chapters predate the nineteenth century?', 'The first is dated 1789.', 'The first is dated 1889.'],
  ['哪部作品在2015年以后出版？','《山风》于2017年出版。','《山风》于2014年出版。'],
  ['Which proposal won 20% of the votes?', 'A won 1/5 of the votes.', 'A won 1/2 of the votes.'],
  ['Which proposal got 1/4 of the votes?', 'A got 25% of the votes.', 'A got 40% of the votes.'],
  ['What happened before 2021?', 'Before 2021 the pier was closed.'],
  ['Which cities were founded after 1890?', 'A was founded after 1890.'],
  ['Which works were finished in 2002?', 'The work dates from the 2000s.'],
  ['Which machine weighs 2500 grams?', 'The machine weighs 2.5 kg. It was built in 1999.'],
]));

test('directed arguments bind across voice and word order, not through loose co-occurrence',()=>paired([
  ['Which firm acquired North Jet?', 'North Jet was acquired by Metro Air.', 'North Jet acquired Metro Air.'],
  ['Which firm did North Jet acquire?', 'North Jet bought Metro Air.', 'North Jet was acquired by Metro Air.'],
  ['Who succeeded Darcy?', 'Darcy was followed by Lee.', 'Darcy succeeded Lee.'],
  ['Which group includes Pine Circle?', 'Pine Circle is a member of Oak Family.', 'Pine Circle includes Oak Family.'],
  ['What is Harbor Point part of?', 'Harbor Point is part of North County.', 'North County is part of Harbor Point.'],
  ['Which island is Bay City located in?', 'Bay City is located in Canal Island.', 'Canal Island is located in Bay City.'],
  ['Which object is larger than Mars?', 'Mars is smaller than Neptune.', 'Neptune is smaller than Mars.'],
  ['Which object is smaller than Mars?', 'Mars is larger than Venus.', 'Mars is smaller than Venus.'],
  ['What is taller than Hill Tower?', 'Pine Tower is taller than Hill Tower.', 'Pine Tower is shorter than Hill Tower.'],
  ['Which brewery did North Gate buy?', 'Old Harbor was bought by North Gate. North Gate was bought by All Malt.'],
  ['Who bought North Gate?', 'North Gate was bought in 1988.'],
  ['Which books did Ada write?', 'Ada wrote book A. It was illustrated by Kai.'],
  ['Who hired Mira?', 'Mira was hired by Jules.'],
  ['What is the history of North Jet?', 'North Jet bought Metro Air.'],
  ['港区属于哪个城市？','港区属于乙城。','乙城属于港区。'],
  ['松果公司收购了谁？','松果公司收购了枫叶公司。','松果公司被枫叶公司收购。'],
  ['谁收购了松果公司？','松果公司被枫叶公司收购。','松果公司收购了枫叶公司。'],
]));

test('bind exact cardinality to its noun; do not borrow an unrelated numeral',()=>paired([
  ['Which crate holds three bottles?', 'Crate D holds 3 bottles.', 'Crate 3 holds five bottles.'],
  ['Which team booked 8 seats?', 'The blue team booked eight seats.', 'The team booked 6 seats in row 8.'],
  ['Which station has two platforms?', 'The station has two platforms and six exits.', 'The station has two exits and six platforms.'],
  ['Which box has at least three cards?', 'Box B has five cards.'],
  ['Which city had three theaters?', 'The city had two theaters and later added one more.'],
  ['Which one of the books was edited?', 'Two of them were edited.'],
  ['哪个仓库有三台机器？','北仓有3台机器。','北仓有两台机器，三台电脑。'],
  ['哪个小组有8位成员？','甲组有八位成员。','甲组有六位成员，在8楼。'],
  ['哪个组有至少三位成员？','甲组有四位成员。'],
]));

test('ability and obligation cannot be silently exchanged',()=>paired([
  ['Which guests are required to register?', 'Day guests must register.', 'Day guests can register if they wish.'],
  ['Which guests have to register?', 'Day guests need to register.', 'Day guests may choose to register.'],
  ['Which employees must attend?', 'All trainees must attend.', 'Attendance is optional. Trainees may attend.'],
  ['Which conditions are always necessary?', 'The test requires A.', 'A is sometimes needed.'],
  ['哪个岗位必须培训？','维修人员需要培训。','维修人员可以自愿培训。'],
  ['Who may register?', 'Applicants must register in person.'],
  ['What must guests do?', 'Guests may rest but must register.'],
  ['Which staff must sign the form?', 'Employees may arrive early. All are required to sign the form.'],
  ['Which groups should we compare?', 'Blue should be compared to green.'],
]));

test('opposition needs the same local neighbor; word senses are not transitive',()=>paired([
  ['Which shop holds a temporary license?', 'Café 5 holds a temporary license.', 'Café 5 holds a permanent license.'],
  ['Which line allows voluntary participation?', 'Line B allows voluntary participation.', 'Line A requires involuntary participation.'],
  ['Which box uses a dry filter?', 'The box uses a dry filter and a wet sponge.', 'This box uses a wet filter.'],
  ['Where is the dry filter?', 'The box is wet. Check the filter.'],
  ['Which shop holds a temporary license?', 'The license is pending. A permanent employee will call.'],
  ['Which gallery was built earlier than the hall?', 'The hall was built later than Gallery One.'],
]));

test('lack of a literal negative does not refute an implicit negative response',()=>paired([
  ['Which routes did not run?', 'The tram stayed in the depot.'],
  ['Who did not participate?', 'The third member stayed home.'],
  ['Who failed to complete the form?', 'Mira left the last page blank.'],
  ['Who was not admitted?', 'The guard turned Lou away.'],
  ['What year did the plan fail?', 'The plan fell apart in 1997.'],
  ['When did the shop refuse to open?', 'The shutters stayed down all summer.'],
  ['哪种设备不能随身携带？','大件音响必须托运。'],
  ['哪位选手没有参加？','小李当时正在休假。'],
  ['哪条路线没有运行？','东线当日因雪封路。'],
  ['What did not need approval?', 'Applications are exempt from review.'],
  ['Which teams did not receive medals?', 'Team C received certificates alone.'],
  ['What could not be copied?', 'The archive was locked.'],
  ['What work was never published?', 'The manuscript remained in the family archive.'],
]));

test('an event in an unrelated sentence cannot invalidate an otherwise possible date',()=>paired([
 ['When was Harbor Hospital closed?', 'Its last patient left in 2018. The city published a report afterwards.', 'Harbor Hospital was founded by a local group in 2018.'],
 ['When was the bridge demolished?', 'The bridge was destroyed in 2018.'],
 ['When was the station purchased?', 'The station was bought in 2001.'],
 ['When did the station close?', 'The station welcomed commuters until 2011.'],
 ['When was the vessel constructed?', 'The vessel was built in 1907.'],
 ['When was the gallery opened?', 'The gallery welcomed its first visitors in 2011. The curator was born in 1955.'],
 ['What year was the system approved?', 'The committee was elected in 2006. Final consent dates to 2010.']
]));

test('event time is not inherited from a proposal, a different predicate or a neighboring milestone',()=>paired([
  ['When was the dock constructed?', 'The dock was built by the city in 2010.', 'The dock was proposed by the city in 2010.'],
  ['When did the gallery open?', 'The gallery opened in a converted home in 2015.', 'The gallery was closed for renovations in 2015.'],
  ['When was the contract signed?', 'The contract was signed in 2010.', 'The contract had to be signed before construction could start in 2010.'],
  ['When did the studio publish its annual report?', 'The studio released its annual report in 2011.', 'The studio proposed publishing its annual report in 2011.'],
  ['When did the club close?', 'The club closed permanently in 2016.', 'The club was founded by the director in 2016.'],
  ['When did the dancers arrive?', 'The dancers arrived at the venue in 2022.', 'The dancers were expected to arrive in 2022.'],
  ['Which work was finished before the 17th century?', 'The work dates to the 16th century.', 'The work dates to the 17th century.'],
  ['When did the museum open?', 'The museum first welcomed visitors in 2002.'],
  ['When did the museum open?', 'The museum has been welcoming visitors since 2002.'],
  ['When was the library founded?', 'Many branches closed in 1988. Its origins go back to 1812.'],
  ['When was the school founded?', 'Its founding coincided with the 2010 festival.'],
  ['When was the project scheduled to start?', 'The project was expected to start in 2012.'],
  ['When did the park open?', 'The park would open an annex in 2014. The park opened in 2010.'],
  ['When was construction originally scheduled?', 'It was originally set to start in 2008.'],
  ['剧场最初预计什么时候开业？','原定于2001年开业。'],
  ['剧场什么时候开业？','剧场在2002年开业。','剧场在2002年计划开业。'],
]));

test('binding two known labels to the wrong noun cannot make a new entity or permission',()=>paired([
  ['Who authorized Lena’s permit?', 'Jo authorized Lena’s permit.', 'Lena arrived. Jo authorized Robin’s permit.'],
  ['Which school issued a permit to Ella?', 'Ella received a permit from North School.', 'Ella issued a permit to North School.'],
  ['What caused Night Fog?', 'Night Fog was caused by a cold front.', 'Night Fog caused a cold front.'],
  ['What resulted from Blue Smoke?', 'Blue Smoke led to red skies.', 'Blue Smoke resulted from red skies.'],
  ['Which part belongs to the first edition?', 'The first edition includes B.', 'The second edition includes B.'],
  ['What was the third trial called?', 'The 3rd trial was named Jet.', 'The 4th trial was named Jet.'],
  ['Which team finished before the first trial?', 'The club finished before trial 1.'],
  ['Which route is the only one open?', 'Only the west lane is open.', 'The west lane is one of several open lanes.'],
  ['Who received the “red stamp”?', 'Sam received the “red stamp”.', 'Sam received the “blue stamp”. Ina received a red ticket.'],
  ['Who approved Sam’s proposal?', 'Sam called. His proposal was approved by Jo.'],
  ['Who helped West Shore?', 'West Shore helped the band. The band helped West Shore.'],
  ['What caused Night Fog?', 'A cold front led to Night Fog.'],
  ['Where is the second edition of the book?', 'Second edition, shelf three.'],
]));

test('possibility and a decision are different propositions even with identical participants',()=>paired([
  ['Who approved the new route?', 'The board approved the new route.', 'The board would approve the new route if costs fell.'],
  ['Which tickets did the gallery issue?', 'The gallery issued day tickets.', 'The gallery was planning to issue day tickets.'],
  ['Who signed the document?', 'Lena signed the document.', 'Lena had to sign the document before release.'],
  ['Which form was accepted?', 'Form A was accepted.', 'Form A could be accepted if countersigned.'],
  ['Who was elected?', 'The board considered Lee. Jo was elected.', 'Jo might be elected.'],
  ['谁签署了新协议？','委员会签署了新协议。','委员会拟于下周签署新协议。'],
  ['谁批准了调整？','主任批准了调整。','调整须由主任批准。'],
  ['谁会批准调整？','调整须由主任批准。'],
  ['Who approved the new route?', 'The board would approve it if costs fell. The board approved the new route in June.'],
  ['Who could approve the new route?', 'The board would approve it if costs fell.'],
  ['Who signed the document?', 'Lena signed it before the contract could expire.'],
  ['Who might be elected?', 'Jo might be elected.'],
  ['What was expected to happen?', 'The tides were expected to rise.'],
]));

test('semantic modifiers stay attached to their own heads and comparisons can invert roles',()=>paired([
  ['Which port handles more cargo than South Bay?', 'South Bay handles less cargo than Delta.', 'Delta handles less cargo than South Bay.'],
  ['Which city opened fewer schools than River City?', 'River City opened more schools than Elm.', 'River City opened fewer schools than Elm.'],
  ['What did North River College publish?', 'North River College published a journal.', 'North River Library published a journal. West Bay College published a catalog.'],
  ['Who designed Green Harbor Gallery?', 'Green Harbor Gallery was created by Sana.', 'Sana created Green Harbor Museum and Blue Harbor Gallery.'],
  ['Which building hosts the Bay View Orchestra?', 'The Bay View Philharmonic Orchestra is in Sunset Hall.'],
  ['Who manages Blue Lake?', 'Blue Lake (BL) is managed by Jo.'],
  ['What does “river glass” mean?', 'River glass was the studio name for green glass.'],
  ['What is the first name of Durand?', 'It was Camille Durand who started it.', 'Durand started it.'],
  ['Which stops did every rider visit?', 'Every rider visited South Park.', 'Not every rider visited South Park.'],
  ['Who was the only member?', 'Dana was the only member.', 'Dana was one of many members.']
]));

test('a literal compound and two unrelated occurrences are different evidence',()=>paired([
  ['Who described “crystal paper”?', 'Jo described crystal paper.', 'Jo described a crystal lens. A paper label was added.'],
  ['What is “new frame rate”?', 'New frame-rate is a rendering option.', 'The new display rate changes with each frame.'],
  ['Who created “Harbor Light”?', 'Harbor Light was created by Lin.', 'The light changed in the harbor.'],
  ['Where is “Silver Pond”?', 'The nearby lake is called Silver Pond.'],
  ['What did the caption say about “North Gallery”?', 'The gallery in the north wing was called North Gallery.'],
  ['What does “USB” mean?', 'Universal Serial Bus.'],
]));
test('causal operator and alleged action must belong to the queried event',()=>paired([
  ['When was the license granted?', 'The license was granted in April 2003.', 'Approval of the license was requested in 2003.'],
  ['When did the committee approve the new site?', 'They accepted the new site in July 2015.', 'In 2015 the proposal was awaiting approval by the committee.'],
  ['When was the stadium built?', 'The stadium was built in 2009.', 'Plans for the construction of the stadium were announced in 2009.'],
  ['When did the studio close?', 'The studio closed in 2018.', 'The studio considered closing in 2018.'],
  ['When did the board approve the plan?', 'Approval was requested in 2010. The board approved the plan in 2011.'],
  ['When did they request approval?', 'The board requested approval in 2015.'],
  ['When was the project proposed?', 'The specification was proposed in 2018.'],
]));
test('generative invariants over alternative names, dates and orientations',()=>{
  let checked=0;
  for(const a of ['Aster Group','Gale Services','Marble Mill','Mint PLC','Pepper Hill']){
    for(const b of ['Indigo Works','Sky Bay','Orange Hall','Seaside','Arrow Park']){
      for(const year of [1878,1944,2001,2027]){
        for(const [active,passive] of [['acquired','acquired'],['bought','bought'],['hired','hired'],['replaced','replaced']]){
          const q='Who '+active+' '+a+'?';
          const rule=compileAnswerInheritance(q);
          for(const [line,state] of [
            [b+' '+active+' '+a+' in '+year+'.','defer'],
            [a+' was '+passive+' by '+b+' in '+year+'.','defer'],
            [a+' '+active+' '+b+' in '+year+'.','reopen'],
            [b+' was '+passive+' by '+a+' in '+year+'.','reopen'],
          ]){
            assert.equal(rule.inspect(line).state,state,q+' '+line);
            checked++;
          }
        }
      }
    }
  }
  assert.equal(checked,1600);
});
