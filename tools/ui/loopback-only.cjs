// External connections are outside the scope of the isolated regression run.
const net=require('node:net');
const connect=net.Socket.prototype.connect;
net.Socket.prototype.connect=function(...args){
 let a=args;
 if(Array.isArray(args[0]))a=args[0];
 const first=a[0];
 const host=typeof first==='number' ? (typeof a[1]==='string'?a[1]:undefined):first?.host;
 if(host && !['localhost','::1','[::1]','0.0.0.0','::','127.0.0.1','::ffff:127.0.0.1'].includes(String(host))&&!/^127\.\d+\.\d+\.\d+$/.test(host)){
   const err=Object.assign(new Error('External network disabled for local tests'),{code:'ENETUNREACH'});
   process.nextTick(()=>this.destroy(err));return this;
 }
 return connect.apply(this,args);
};
