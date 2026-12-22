// Exact bounds within a declared, finite binary model. No statistical
// learning, randomization assumptions or observational labels are required.
const bit=x=>x===0||x===1;

// Minimum-cost perfect matching, one-based dual potentials and a dummy sink.
// Missing edges are hard omissions, not a large heuristic penalty.
function match(costs) {
  const n=costs.length;
  const u=Array(n+1).fill(0),v=Array(n+1).fill(0),p=Array(n+1).fill(0),way=Array(n+1).fill(0);
  for(let i=1;i<=n;i++){
    p[0]=i;
    const slack=Array(n+1).fill(Infinity),used=Array(n+1).fill(false);
    let at=0;
    do {
      used[at]=true;
      const row=p[at];
      let next=0,delta=Infinity;
      for(let j=1;j<=n;j++)if(!used[j]){
        const cur=costs[row-1][j-1]-u[row]-v[j];
        if(cur<slack[j]){slack[j]=cur;way[j]=at;}
        if(slack[j]<delta){delta=slack[j];next=j;}
      }
      if(!Number.isFinite(delta))return null;
      for(let j=0;j<=n;j++){
        if(used[j]){u[p[j]]+=delta;v[j]-=delta;}
        else if(j)slack[j]-=delta;
      }
      at=next;
    } while(p[at]);
    do {
      const prior=way[at];
      p[at]=p[prior];
      at=prior;
    }while(at);
  }
  const columns=Array(n);
  for(let j=1;j<=n;j++)columns[p[j]-1]=j-1;
  const cost=columns.reduce((sum,j,i)=>sum+costs[i][j],0);
  return {cost,columns};
}

export function effectEnvelope({exposures,results,allowed,truncated=false},{limit=128}={}) {
  const n=exposures.length;
  if(!n||results.length!==n||truncated||n>limit)return {state:'incomplete',range:[-1,1]};
  if(!exposures.every(bit)||!results.every(y=>y===null||bit(y)))throw Error('binary observations required; null marks a missing result');
  if(!Array.isArray(allowed)||allowed.length!==n||allowed.some(r=>!Array.isArray(r)||r.length!==n||r.some(x=>typeof x!=='boolean')))throw Error('explicit feasible-edge matrix required');
  // Minimum/maximum mismatches. An unobserved response may be either bit.
  const solve=(maximize)=>match(exposures.map((x,i)=>results.map((y,j)=>
    !allowed[i][j]?Infinity:y===null?0:Number(maximize?x===y:x!==y))));
  const low=solve(false),high=solve(true);
  if(!low||!high)return {state:'no-feasible-linkage',range:[-1,1]};
  const dMin=low.cost,dMax=n-high.cost;
  return {state:'partial',n,dMin,dMax,
    numerator:[-dMax||0,n-dMin],range:[-dMax/n||0,(n-dMin)/n],
    leastDiscord:low.columns,mostDiscord:high.columns};
}

// Observationally equivalent worlds. In both, the switch is seen at time
// 0 and the response at time 1. Only the structural equation differs.
export function twoWorlds(){
  return ['causal','common-cause'].map(model=>{
    const units=[0,1];
    const outcome=(x,u)=>model==='causal'?x:u;
    return {model,observed:units.map(u=>[u,outcome(u,u)]),
      effect:units.reduce((v,u)=>v+outcome(1,u)-outcome(0,u),0)/units.length};
  });
}

// Demonstrate a bounded intervention on a pure local state transition.
// No real settings are changed. Never promote this to a user's real cause.
export function replayToy(state){
  if(typeof state?.blocked!=='boolean'||typeof state?.independentRecovery!=='boolean')throw Error('explicit initial conditions required');
  const execute=rollback=>Number(!state.blocked||rollback||state.independentRecovery);
  const without=execute(false),withAction=execute(true);
  return {without,withAction,effect:withAction-without,scope:'toy-transition-only'};
}
