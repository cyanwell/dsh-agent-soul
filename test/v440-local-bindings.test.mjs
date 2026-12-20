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
