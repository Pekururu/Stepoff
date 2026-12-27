import java.io.*;import java.util.*;import java.util.zip.*;import java.lang.reflect.*;import javax.crypto.*;import javax.crypto.spec.*;
public class Make{
 static final String D="fr.soe.a3s.domain.",C=D+"configration.",K="fr.soe.a3s.constant.";
 static Field f(Class<?> c,String n)throws Exception{for(;c!=null;c=c.getSuperclass())try{Field f=c.getDeclaredField(n);f.setAccessible(true);return f;}catch(NoSuchFieldException e){}throw new NoSuchFieldException(n);}
 static Object set(Object o,Object... kv)throws Exception{for(int i=0;i<kv.length;i+=2)f(o.getClass(),(String)kv[i]).set(o,kv[i+1]);return o;}
 static Object neu(String n)throws Exception{Class<?> c=Class.forName(n);sun.reflect.ReflectionFactory r=sun.reflect.ReflectionFactory.getReflectionFactory();
  try{Constructor<?> k=c.getDeclaredConstructor();k.setAccessible(true);return k.newInstance();}catch(NoSuchMethodException e){return r.newConstructorForSerialization(c,Object.class.getDeclaredConstructor()).newInstance();}}
 @SuppressWarnings({"unchecked","rawtypes"}) static Object en(String n,String v)throws Exception{return Enum.valueOf((Class)Class.forName(n),v);}
 static Object leaf(Object p,String n,boolean s,Object... x)throws Exception{Object o=neu(D+"TreeLeaf");set(o,"name",n,"parent",p,"selected",s);return set(o,x);}
 static Object dir(Object p,String n)throws Exception{return set(neu(D+"TreeDirectory"),"name",n,"parent",p,"list",new ArrayList<Object>());}
 @SuppressWarnings("unchecked") static void add(Object d,Object... x)throws Exception{((List<Object>)f(d.getClass(),"list").get(d)).addAll(Arrays.asList(x));}
 static void write(File f,Object o,boolean seal)throws Exception{f.getParentFile().mkdirs();if(seal){byte[] k={1,0x72,0x43,0x3E,0x1C,0x7A,0x55,0,1,0x72,0x43,0x3E,0x1C,0x7A,0x55,0x4F};Cipher c=Cipher.getInstance("AES");c.init(1,new SecretKeySpec(k,"AES"));o=new SealedObject((Serializable)o,c);}
  try(ObjectOutputStream s=new ObjectOutputStream(new GZIPOutputStream(new FileOutputStream(f)))){s.writeObject(o);}}
 static Object profile(boolean fork,String name,String player,String extra,boolean aceOn)throws Exception{
  Object root=dir(null,"racine"),unit=dir(root,"Unit"),sub=dir(unit,"Terrain"),ev=dir(root,"Training");
  set(ev,"modsetType",en(K+"ModsetType","EVENT"),"modsetRepositoryName","Example FTP");
  add(unit,leaf(unit,"@CBA_A3",true),leaf(unit,"@ace",aceOn),fork?leaf(unit,"gm",true,"dlcAppId","1042220"):leaf(unit,"GM",true),sub);
  add(sub,leaf(sub,"@Terrain",false));
  add(ev,leaf(ev,"@CBA_A3",false),leaf(ev,"@Later",false));
  add(root,unit,ev);
  Object lo=set(neu(C+"LauncherOptions"),"gameProfile",player,"showScriptErrors",true,"noPause",true,"noSplashScreen",true,"enableHT",true,"cpuCountSelection",6,"exThreadsSelection","7","maxMemorySelection","8192","mallocSelection","system","arma3ExePath","Z:\\Example\\Arma 3\\arma3battleye.exe");
  List<String> prio=new ArrayList<>(List.of("@ace","@cba_a3","gm"));
  return set(neu(D+"Profile"),"name",name,"tree",root,"additionalParameters",extra,"addonNamesByPriority",prio,"addonSearchDirectories",f(Class.forName(D+"Profile"),"addonSearchDirectories").getType()==Set.class?new LinkedHashSet<>(List.of("Z:\\Example\\Mods")):new ArrayList<>(List.of("Z:\\Example\\Mods")),"launcherOptions",lo);}
 static Object repo(String name,String cls,String type,String url,String port,String login,String pw)throws Exception{
  Object p=set(neu(D+cls),"url",url,"port",port,"login",login,"password",pw,"protocolType",en(K+"ProtocolType",type));
  return set(neu(D+"repository.Repository"),"name",name,"protocole",p,"defaultDownloadLocation","Z:\\Example\\Mods");}
 public static void main(String[] a)throws Exception{boolean fork=a[0].equals("fork");File out=new File(a[1]);
  File cfg=new File(out,fork?"configuration":"resources/configuration"),reps=new File(out,fork?"repositories":"resources/ftp"),pr=new File(out,"profiles");
  Object srv=set(neu(C+"FavoriteServer"),"name","Example server","ipAddress","192.0.2.10","port",2302,"password","fixture-secret","selected",true,"modsetName","Unit");
  Object srv2=set(neu(C+"FavoriteServer"),"name","","ipAddress","example.invalid","port",2402,"password","");
  List<Object> l=new ArrayList<>(List.of(srv,srv2));
  write(new File(cfg,"a3s.cfg"),set(neu(C+"Configuration"),"favoriteServers",l,"profileName","Main","serverName","Example server"),false);
  write(new File(pr,"Main.a3s.profile"),profile(fork,"Main","Test Pilot","-skipIntro -mod=evil \"-par=C:\\My Files\\x.txt\"",true),false);
  write(new File(pr,"Zeus.a3s.profile"),profile(fork,"Zeus",null,null,false),false);
  write(new File(reps,"Example_FTP.a3s.repository"),repo("Example FTP","Ftp","FTP","ftp.example.invalid/mods","2121","unit user","p@ss:w/rd"),true);
  write(new File(reps,"Example_HTTPS.a3s.repository"),repo("Example HTTPS","Http","HTTPS","example.invalid/repo","443","anonymous",""),true);
  write(new File(reps,"Example_HTTP.a3s.repository"),repo("Example HTTP","Http","HTTP","example.invalid/repo","80","",""),true);
 }}
