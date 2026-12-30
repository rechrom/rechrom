// ScriptRegexp as URLPattern uses it (url_pattern_component.cc:278-283,
// 369-394; webapi_fetch `url_pattern::script_regexp`): the realm's
// intrinsic RegExp with the 'v' flag ('vi' for ignoreCase), captured before
// author script can replace it. op 0: whether `source` compiles; op 1: the
// capture values (undefined for a group that did not participate) of a
// match of `input` at index 0, or null. Compiled expressions are kept per
// source and flags, as Blink keeps one ScriptRegexp per Component.
const urlPatternRegExp = RegExp, urlPatternExec = RegExp.prototype.exec;
const urlPatternApply = Reflect.apply, urlPatternMap = Map;
const urlPatternMapGet = Map.prototype.get, urlPatternMapSet = Map.prototype.set;
let urlPatternCache = new urlPatternMap(), urlPatternCached = 0;
wrap('__urlPatternRegExp',function(op,source,ignoreCase,input){
  const flags=ignoreCase?'vi':'v', key=flags+'/'+source;
  let re=urlPatternApply(urlPatternMapGet,urlPatternCache,[key]);
  if(re===undefined){
    try{re=new urlPatternRegExp(source,flags);}catch(e){return op===0?false:null;}
    if(++urlPatternCached>1024){urlPatternCache=new urlPatternMap();urlPatternCached=1;}
    urlPatternApply(urlPatternMapSet,urlPatternCache,[key,re]);
  }
  if(op===0)return true;
  const match=urlPatternApply(urlPatternExec,re,[input]);
  if(match===null||match.index!==0)return null;
  const groups=[];
  for(let i=1;i<match.length;++i)groups[i-1]=match[i];
  return groups;
});
