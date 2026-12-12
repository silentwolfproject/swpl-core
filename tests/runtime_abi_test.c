#include "../crates/swpl/runtime/swpl_runtime.h"
#include <assert.h>
#include <inttypes.h>
#include <math.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#if defined(_WIN32)
#include <direct.h>
#else
#include <unistd.h>
#endif
static int64_t answer(SwplObject *self,const int64_t *args,size_t argc){(void)self;return argc?args[0]+3:3;}
static int64_t throwing_thunk(void *context){
  (void)context;
  void *temporary_roots[1]={NULL}; SwplRootFrame temporary_frame;
  swpl_gc_push_frame(&temporary_frame,temporary_roots,1);
  swpl_exception_raise_named("ValueError","unwind across generated frame");
  return 99;
}
static int64_t normal_thunk(void *context){return (int64_t)(intptr_t)context+1;}
static int64_t nested_catch_thunk(void *context){
  (void)context; int64_t nested_result=0;
  int caught=swpl_exception_invoke(throwing_thunk,NULL,&nested_result);
  if(caught!=1||swpl_exception_pending()!=1)return -1;
  swpl_exception_clear(); return 77;
}
int main(int argc,char **argv){
  swpl_sys_init(argc,argv);
  /* The io section below writes under logs/; create it so the test is
     self-contained on a clean checkout (result ignored: EEXIST is fine). */
#if defined(_WIN32)
  _mkdir("logs");
#else
  mkdir("logs",0777);
#endif
  /* Portable filesystem primitives: size, directory classification, streaming copy,
     current-directory changes, and empty-directory removal. */
  const char *runtime_test_file="swpl_runtime_test.tmp";
  const char *runtime_copy_file="swpl_runtime_test.copy";
  const char *runtime_test_dir="swpl_runtime_test_dir";
  swpl_set_string(28,runtime_test_file);swpl_set_string(29,runtime_copy_file);swpl_set_string(30,runtime_test_dir);
  swpl_set_string(31,"runtime filesystem payload");
  assert(swpl_write_text_ids(28,31)==1);
  assert(swpl_file_exists_id(28)==1&&swpl_file_size_id(28)==26);
  assert(swpl_copy_file_ids(28,29)==1&&swpl_file_size_id(29)==26);
  assert(swpl_is_dir_id(28)==0&&swpl_is_dir_id(30)==0);
  assert(swpl_os_mkdir_id(30)==1&&swpl_is_dir_id(30)==1);
  assert(swpl_os_rmdir_id(30)==1&&swpl_is_dir_id(30)==0);
  assert(swpl_os_rename_ids(29,30)==1&&swpl_file_exists_id(30)==1);
  assert(swpl_remove_file_id(28)==1&&swpl_remove_file_id(30)==1);
  assert(swpl_file_size_id(28)==-1&&swpl_copy_file_ids(28,29)==0);
  swpl_set_string(33,"swpl_file_handle_test.tmp");swpl_set_string(34,"w+");swpl_set_string(35,"first line\nsecond");
  int64_t file=swpl_file_open_ids(33,34);assert(file>0);
  assert(swpl_file_write(file,35)==17&&swpl_file_tell(file)==17&&swpl_file_flush(file)==1);
  assert(swpl_file_seek(file,0,0)==0);
  int64_t first_line=swpl_file_readline(file);swpl_set_string(36,"first line\n");
  assert(first_line>=0&&swpl_string_equal_id(first_line,36)==1&&swpl_file_tell(file)==11);
  int64_t second=swpl_file_read(file,-1);swpl_set_string(37,"second");
  assert(second>=0&&swpl_string_equal_id(second,37)==1);
  int64_t end_of_file=swpl_file_read(file,10);assert(end_of_file>=0&&swpl_str_len_id(end_of_file)==0);
  int64_t end_of_line=swpl_file_readline(file);assert(end_of_line>=0&&swpl_str_len_id(end_of_line)==0);
  assert(swpl_file_read(file,-2)==-1&&swpl_exception_pending()==1);swpl_exception_clear();
  assert(swpl_file_seek(file,0,3)==-1&&swpl_exception_pending()==1);swpl_exception_clear();
  assert(swpl_file_close(file)==1&&swpl_exception_pending()==0);
  assert(swpl_file_tell(file)==-1&&swpl_exception_pending()==1);swpl_exception_clear();
  assert(swpl_file_close(file)==0&&swpl_exception_pending()==1);swpl_exception_clear();
  swpl_set_string(38,"r");file=swpl_file_open_ids(33,38);assert(file>0);
  assert(swpl_file_seek(file,0,2)==17&&swpl_file_close(file)==1);
  swpl_set_string(39,"invalid");assert(swpl_file_open_ids(33,39)==-1&&swpl_exception_pending()==1);swpl_exception_clear();
  swpl_set_string(40,"OSError");swpl_set_string(41,"swpl_file_handle_missing.tmp");(void)swpl_remove_file_id(41);
  assert(swpl_file_open_ids(41,38)==-1&&swpl_exception_matches(40)==1);swpl_exception_clear();
  assert(swpl_remove_file_id(33)==1);
  swpl_set_string(32,".");assert(swpl_os_chdir_id(32)==1);
  assert(swpl_sys_argc()==argc);
  assert(swpl_runtime_abi_version()==SWPL_ABI_VERSION);
  swpl_set_string(0,"SW");swpl_set_string(1,"PL");int64_t joined=swpl_string_concat_id(0,1);assert(swpl_str_len_id(joined)==4);
  int64_t any_left=swpl_any_box(1,7),any_right=swpl_any_box(1,5);
  int64_t any_sum=swpl_any_binary(any_left,any_right,1);
  assert(swpl_any_tag(any_sum)==1&&swpl_any_unbox(any_sum,1)==12);
  assert(swpl_any_binary(any_left,any_right,10)==0&&swpl_any_binary(any_left,any_right,8)==0);
  double any_float_number=2.5;int64_t any_float_bits;memcpy(&any_float_bits,&any_float_number,sizeof(any_float_bits));
  int64_t any_float=swpl_any_box(2,any_float_bits),any_mixed=swpl_any_binary(any_left,any_float,1);
  assert(swpl_any_tag(any_mixed)==2);
  double any_mixed_number;int64_t any_mixed_bits=swpl_any_unbox(any_mixed,2);memcpy(&any_mixed_number,&any_mixed_bits,sizeof(any_mixed_number));
  assert(any_mixed_number==9.5&&swpl_any_truth(any_float)==1);
  swpl_set_string(130,"dynamic ");swpl_set_string(131,"text");
  int64_t any_text=swpl_any_binary(swpl_any_box(4,130),swpl_any_box(4,131),1);
  swpl_set_string(132,"dynamic text");assert(swpl_any_tag(any_text)==4&&swpl_string_equal_id(swpl_any_unbox(any_text,4),132)==1);
  assert(swpl_any_truth(swpl_any_box(5,0))==0);
  assert(swpl_any_unary(any_left,1)!=0&&swpl_any_unbox(swpl_any_unary(any_left,1),1)==-7);
  assert(swpl_any_binary(any_text,any_left,1)==0&&swpl_exception_pending()==1);swpl_exception_clear();
  swpl_set_string(2,"same");swpl_set_string(3,"same");swpl_set_string(4,"different");
  assert(swpl_string_equal_id(2,3)==1&&swpl_string_equal_id(2,4)==0);
  swpl_set_string(5,"Header: value");swpl_set_string(6,"value");swpl_set_string(7,"Header");swpl_set_string(8,"");
  assert(swpl_str_contains_ids(5,6)==1&&swpl_str_contains_ids(5,4)==0);
  assert(swpl_str_starts_with_ids(5,7)==1&&swpl_str_starts_with_ids(5,8)==1);
  assert(swpl_str_ends_with_ids(5,6)==1&&swpl_str_ends_with_ids(5,8)==1);
  assert(swpl_str_find_bytes_ids(5,6)==8&&swpl_str_find_bytes_ids(5,4)==-1&&swpl_str_find_bytes_ids(5,8)==0);
  swpl_set_string(90,"a\xc3\xa9\xf0\x9f\x99\x82z");swpl_set_string(91,"a");swpl_set_string(92,"\xc3\xa9");swpl_set_string(93,"\xf0\x9f\x99\x82");swpl_set_string(94,"IndexError");swpl_set_string(95,"z");
  assert(swpl_string_compare_id(91,95)<0&&swpl_string_compare_id(95,92)<0);
  assert(swpl_string_compare_id(92,93)<0&&swpl_string_compare_id(92,92)==0);
  assert(swpl_str_len_id(90)==4);
  assert(swpl_string_equal_id(swpl_str_index_id(90,0),91)==1);
  assert(swpl_string_equal_id(swpl_str_index_id(90,1),92)==1);
  assert(swpl_string_equal_id(swpl_str_index_id(90,2),93)==1);
  assert(swpl_string_equal_id(swpl_str_index_id(90,-3),92)==1);
  assert(swpl_string_equal_id(swpl_str_index_id(90,-1),95)==1);
  assert(swpl_str_index_id(90,4)==-1&&swpl_exception_matches(94)==1);swpl_exception_clear();
  assert(swpl_str_index_id(90,-5)==-1&&swpl_exception_matches(94)==1);swpl_exception_clear();
  assert(swpl_str_index_id(90,INT64_MIN)==-1&&swpl_exception_matches(94)==1);swpl_exception_clear();
  swpl_set_string(96,"UnicodeError");swpl_set_string(97,"");
  assert(swpl_str_len_id(97)==0);
  assert(swpl_str_index_id(97,0)==-1&&swpl_exception_matches(94)==1);swpl_exception_clear();
  assert(swpl_str_index_id(97,-1)==-1&&swpl_exception_matches(94)==1);swpl_exception_clear();
  swpl_set_string(98,"\xc3x");swpl_set_string(99,"\xe0\x80\x80");swpl_set_string(100,"\xf0\x9f");
  assert(swpl_str_len_id(98)==-1&&swpl_exception_matches(96)==1);swpl_exception_clear();
  assert(swpl_string_compare_id(98,91)==0&&swpl_exception_matches(96)==1);swpl_exception_clear();
  assert(swpl_str_index_id(99,0)==-1&&swpl_exception_matches(96)==1);swpl_exception_clear();
  assert(swpl_str_len_id(100)==-1&&swpl_exception_matches(96)==1);swpl_exception_clear();
  swpl_set_string(42,"alpha::beta::");swpl_set_string(43,"::");swpl_set_string(44,"-");
  void *split_parts=swpl_str_split_ids(42,43);assert(split_parts&&swpl_list_len(split_parts)==3);
  int64_t part=swpl_list_get(split_parts,0);swpl_set_string(45,"alpha");assert(swpl_string_equal_id(part,45)==1);
  part=swpl_list_get(split_parts,1);swpl_set_string(46,"beta");assert(swpl_string_equal_id(part,46)==1);
  part=swpl_list_get(split_parts,2);assert(swpl_str_len_id(part)==0);
  int64_t joined_parts=swpl_str_join_ids(44,split_parts);swpl_set_string(47,"alpha-beta-");assert(swpl_string_equal_id(joined_parts,47)==1);
  swpl_set_string(48,"one one");swpl_set_string(49,"one");swpl_set_string(50,"two");
  int64_t replaced=swpl_str_replace_ids(48,49,50);swpl_set_string(51,"two two");assert(swpl_string_equal_id(replaced,51)==1);
  swpl_set_string(52,"");assert(swpl_str_split_ids(42,52)==NULL&&swpl_exception_pending()==1);swpl_exception_clear();
  swpl_set_string(60,"127.0.0.1");swpl_set_string(61,"loopback tcp");
  int64_t listener=swpl_tcp_listen_ids(60,0);assert(listener>0&&swpl_exception_pending()==0);
  int64_t port=swpl_tcp_local_port(listener);assert(port>0&&port<=65535);
  int64_t client=swpl_tcp_connect_ids(60,port);assert(client>0&&swpl_exception_pending()==0);
  assert(swpl_tcp_send(client,61)==12);
  int64_t accepted=swpl_tcp_accept(listener);assert(accepted>0&&swpl_exception_pending()==0);
  int64_t received=swpl_tcp_recv(accepted,64);assert(received>=0);
  swpl_set_string(62,"loopback tcp");assert(swpl_string_equal_id(received,62)==1);
  assert(swpl_tcp_local_port(client)>0);
  assert(swpl_tcp_close(accepted)==1&&swpl_tcp_close(client)==1&&swpl_tcp_close(listener)==1);
  swpl_set_string(63,"ValueError");
  assert(swpl_tcp_close(client)==0&&swpl_exception_matches(63)==1);swpl_exception_clear();
  assert(swpl_tcp_connect_ids(60,65536)==-1&&swpl_exception_matches(63)==1);swpl_exception_clear();
  assert(swpl_tcp_connect_timeout_ids(60,80,-1)==-1&&swpl_exception_matches(63)==1);swpl_exception_clear();
  listener=swpl_tcp_listen_ids(60,0);port=swpl_tcp_local_port(listener);
  client=swpl_tcp_connect_ids(60,port);accepted=swpl_tcp_accept(listener);
  assert(swpl_tcp_set_timeout(accepted,20,20)==1);
  assert(swpl_tcp_recv_bytes(accepted,16)==NULL&&swpl_exception_pending()==1);swpl_exception_clear();
  void*binary=swpl_list_new();swpl_list_push(binary,0);swpl_list_push(binary,255);swpl_list_push(binary,128);
  assert(swpl_tcp_send_bytes(client,binary)==3);
  void*binary_read=swpl_tcp_recv_bytes(accepted,16);assert(binary_read&&swpl_list_len(binary_read)==3);
  assert(swpl_list_get(binary_read,0)==0&&swpl_list_get(binary_read,1)==255&&swpl_list_get(binary_read,2)==128);
  assert(swpl_tcp_close(accepted)==1&&swpl_tcp_close(client)==1&&swpl_tcp_close(listener)==1);
  void*udp_server=swpl_list_new();swpl_list_push(udp_server,0);swpl_list_push(udp_server,255);swpl_list_push(udp_server,42);
  int64_t udp=swpl_udp_bind_ids(60,0),udp_sender=swpl_udp_bind_ids(60,0);
  int64_t udp_port=swpl_tcp_local_port(udp);assert(udp>0&&udp_sender>0&&udp_port>0);
  assert(swpl_udp_send_to(udp_sender,60,udp_port,udp_server)==3);
  void*udp_packet=swpl_udp_recv_from(udp,32);assert(udp_packet&&swpl_list_len(udp_packet)==3);
  assert(swpl_list_get(udp_packet,0)==0&&swpl_list_get(udp_packet,1)==255&&swpl_list_get(udp_packet,2)==42);
  int64_t udp_peer=swpl_udp_peer_host_id(udp),udp_peer_port=swpl_udp_peer_port(udp);
  assert(udp_peer>=0&&swpl_string_equal_id(udp_peer,60)==1&&udp_peer_port==swpl_tcp_local_port(udp_sender));
  assert(swpl_udp_send_to(udp,udp_peer,udp_peer_port,udp_server)==3);
  udp_packet=swpl_udp_recv_from(udp_sender,32);assert(udp_packet&&swpl_list_len(udp_packet)==3);
  assert(swpl_tcp_close(udp)==1&&swpl_tcp_close(udp_sender)==1);
  int64_t argv0=swpl_sys_argv_id(0);assert(argv0>=0&&swpl_str_len_id(argv0)>0);
  assert(swpl_sys_argv_id(-1)==-1&&swpl_exception_pending()==1);swpl_exception_clear();
  int64_t platform=swpl_sys_platform_id(),version=swpl_sys_version_id();assert(platform>=0&&version>=0&&swpl_str_len_id(platform)>0&&swpl_str_len_id(version)>0);
  swpl_sys_set_version("SWPL runtime ABI test");version=swpl_sys_version_id();assert(version>=0&&swpl_str_len_id(version)==21);
  const size_t offsets[]={0}; const SwplGcDescriptor desc={1,offsets};
  const char *names[]={"answer"}; const SwplMethod methods[]={answer};
  const SwplVTable vt={1,names,methods};
  const SwplClass klass={1,"Node",sizeof(void*),&desc,&vt,NULL};
  const SwplClass derived={2,"DerivedNode",sizeof(void*),&desc,&vt,&klass};
  SwplObject *parent=swpl_object_alloc(&klass),*child=swpl_object_alloc(&derived);assert(parent&&child);
  assert(swpl_object_class(child)==&derived&&swpl_object_is_a(child,&derived)==1&&swpl_object_is_a(child,&klass)==1&&swpl_object_is_a(parent,&derived)==0);
  const char *registered_names[]={"answer"}; const SwplMethod registered_methods[]={answer};
  const SwplClass *registered_base=swpl_class_register(101,"RegisteredBase",0,sizeof(void*),offsets,1,registered_names,registered_methods,1);
  const SwplClass *registered_derived=swpl_class_register(102,"RegisteredDerived",101,sizeof(void*),offsets,1,registered_names,registered_methods,1);
  assert(registered_base&&registered_derived&&registered_derived->base==registered_base);
  assert(registered_derived->gc&&registered_derived->gc->field_count==1);
  swpl_set_string(24,"RegisteredDerived");swpl_set_string(25,"answer");swpl_set_string(26,"RegisteredBase");swpl_set_string(27,"Unrelated");
  SwplObject *registered_object=swpl_object_new(102);assert(registered_object);
  SwplObject *registered_by_name=swpl_object_new_by_name_id(24);assert(registered_by_name);
  assert(swpl_object_is_instance_of_name_id(registered_by_name,24)==1);
  assert(swpl_object_is_instance_of_name_id(registered_by_name,26)==1);
  assert(swpl_object_is_instance_of_name_id(registered_by_name,27)==0);
  assert(swpl_object_is_a(registered_object,registered_base)==1&&swpl_object_call(registered_object,"answer",NULL,0)==3);
  assert(swpl_object_call_id(registered_object,25,NULL,0)==3);
  swpl_object_field_set(parent,0,(int64_t)(intptr_t)child);
  assert((SwplObject*)(intptr_t)swpl_object_field_get(parent,0)==child);
  assert(swpl_object_ref_count(child)==2);
  assert(swpl_object_retain(child)==child&&swpl_object_ref_count(child)==3);
  swpl_object_release(child);assert(swpl_object_ref_count(child)==2);
  void *roots[]={parent}; SwplRootFrame frame;swpl_gc_push_frame(&frame,roots,1);
  swpl_gc_collect();assert(swpl_gc_live_objects()==2);
  int64_t arg=39;assert(swpl_object_call(parent,"answer",&arg,1)==42);
  swpl_set_string(20,"ValueError");swpl_set_string(21,"bad value");swpl_set_string(22,"Exception");
  int64_t trampoline_result=-1;
  assert(swpl_exception_invoke(normal_thunk,(void*)(intptr_t)41,&trampoline_result)==0&&trampoline_result==42);
  assert(swpl_exception_invoke(throwing_thunk,NULL,&trampoline_result)==1);
  assert(swpl_exception_pending()==1&&swpl_exception_matches(20)==1);
  swpl_exception_clear();
  assert(swpl_exception_invoke(nested_catch_thunk,NULL,&trampoline_result)==0&&trampoline_result==77);
  assert(swpl_exception_pending()==0);
  swpl_exception_raise(20,21);assert(swpl_exception_pending()==1);
  assert(swpl_exception_type()==20&&swpl_exception_message()==21);
  assert(swpl_exception_matches(20)==1&&swpl_exception_matches(22)==1&&swpl_exception_matches(-1)==1);
  assert(swpl_exception_matches(21)==0);swpl_exception_clear();assert(swpl_exception_pending()==0);
  assert(swpl_object_call(parent,"missing",NULL,0)==0);assert(swpl_exception_pending()==1);
  swpl_set_string(23,"AttributeError");assert(swpl_exception_matches(23)==1);assert(swpl_exception_message()>=0);swpl_exception_clear();
  swpl_gc_pop_frame(&frame);
  int64_t any_child=swpl_any_box(6,(int64_t)(intptr_t)child);void *any_object_root[]={ (void*)(intptr_t)any_child };SwplRootFrame any_object_frame;swpl_gc_push_frame(&any_object_frame,any_object_root,1);
  swpl_gc_collect();assert(swpl_gc_live_objects()==1&&swpl_any_unbox(any_child,6)==(int64_t)(intptr_t)child);
  swpl_gc_pop_frame(&any_object_frame);swpl_gc_collect();assert(swpl_gc_live_objects()==0);
  /* Sweeping an unreachable owner must release its edge to a separately rooted child. */
  SwplObject *owner=swpl_object_alloc(&klass),*survivor=swpl_object_alloc(&klass);assert(owner&&survivor);
  swpl_object_field_set(owner,0,(int64_t)(intptr_t)survivor);assert(swpl_object_ref_count(survivor)==2);
  void *survivor_root[]={survivor};SwplRootFrame survivor_frame;swpl_gc_push_frame(&survivor_frame,survivor_root,1);
  swpl_gc_collect();assert(swpl_gc_live_objects()==1&&swpl_object_ref_count(survivor)==1);
  swpl_gc_pop_frame(&survivor_frame);swpl_gc_collect();assert(swpl_gc_live_objects()==0);
  /* A long chain must be traced iteratively (without recursive C-stack growth),
     and allocation-triggered collections must honor the generated root frame. */
  enum { DEEP_GC_NODES = 20000 };
  void **deep_roots=(void**)calloc(DEEP_GC_NODES,sizeof(void*));assert(deep_roots);
  SwplRootFrame deep_frame;swpl_gc_push_frame(&deep_frame,deep_roots,DEEP_GC_NODES);
  for(size_t i=0;i<DEEP_GC_NODES;i++){deep_roots[i]=swpl_object_alloc(&klass);assert(deep_roots[i]);}
  for(size_t i=1;i<DEEP_GC_NODES;i++)swpl_object_field_set((SwplObject*)deep_roots[i],0,(int64_t)(intptr_t)deep_roots[i-1]);
  for(size_t i=0;i+1<DEEP_GC_NODES;i++)deep_roots[i]=NULL;
  swpl_gc_collect();assert(swpl_gc_live_objects()==DEEP_GC_NODES);
  deep_roots[DEEP_GC_NODES-1]=NULL;swpl_gc_pop_frame(&deep_frame);swpl_gc_collect();
  assert(swpl_gc_live_objects()==0);free(deep_roots);
  void *list=swpl_list_new();swpl_list_push(list,10);swpl_list_push(list,32);assert(swpl_list_len(list)==2);assert(swpl_list_pop(list)==32);assert(swpl_list_get(list,0)==10);swpl_list_set(list,0,11);assert(swpl_list_get(list,0)==11);
  assert(swpl_floor_mod_f64(-5.5,2.0)==0.5&&swpl_floor_mod_f64(5.5,-2.0)==-0.5);
  assert(swpl_floor_mod_f64(6.0,-3.0)==0.0&&signbit(swpl_floor_mod_f64(6.0,-3.0)));
  swpl_set_string(1100,"ZeroDivisionError");assert(swpl_floor_mod_f64(1.0,0.0)==0.0&&swpl_exception_matches(1100)==1);swpl_exception_clear();
  void *exclusive_range=swpl_range_list(2,5,0);assert(exclusive_range&&swpl_list_len(exclusive_range)==3);assert(swpl_list_get(exclusive_range,0)==2&&swpl_list_get(exclusive_range,2)==4);
  void *inclusive_range=swpl_range_list(1,3,1);assert(inclusive_range&&swpl_list_len(inclusive_range)==3);assert(swpl_list_get(inclusive_range,0)==1&&swpl_list_get(inclusive_range,2)==3);
  void *singleton_range=swpl_range_list(INT64_MAX,INT64_MAX,1);assert(singleton_range&&swpl_list_len(singleton_range)==1&&swpl_list_get(singleton_range,0)==INT64_MAX);
  void *empty_exclusive_range=swpl_range_list(4,4,0);void *descending_range=swpl_range_list(5,2,1);assert(empty_exclusive_range&&swpl_list_len(empty_exclusive_range)==0);assert(descending_range&&swpl_list_len(descending_range)==0);
  void *map=swpl_map_new();swpl_map_set(map,7,70);swpl_map_set(map,9,90);swpl_map_set(map,7,71);assert(swpl_map_len(map)==2);assert(swpl_map_get(map,7)==71);assert(swpl_map_get(map,9)==90);assert((swpl_map_key_at(map,0)==7||swpl_map_key_at(map,1)==7));for(int64_t i=0;i<128;i++)swpl_map_set(map,i,i*3);assert(swpl_map_len(map)==128);for(int64_t i=0;i<128;i++)assert(swpl_map_get(map,i)==i*3);
  void *string_map=swpl_map_new();swpl_map_set_str(string_map,2,100);assert(swpl_map_get_str(string_map,3)==100);swpl_map_set_str(string_map,3,101);assert(swpl_map_len(string_map)==1&&swpl_map_get_str(string_map,2)==101);
  char string_keys[96][24];for(int64_t i=0;i<96;i++){snprintf(string_keys[i],sizeof(string_keys[i]),"header-%" PRId64,i);swpl_set_string(100+i,string_keys[i]);swpl_map_set_str(string_map,100+i,i+200);}
  assert(swpl_map_len(string_map)==97);for(int64_t i=0;i<96;i++)assert(swpl_map_get_str(string_map,100+i)==i+200);
  assert(swpl_map_contains_str(string_map,3)==1&&swpl_map_contains_str(string_map,4)==0);
  assert(swpl_map_remove_str(string_map,100+31)==1&&swpl_map_remove_str(string_map,100+31)==0);
  assert(swpl_map_len(string_map)==96&&swpl_map_contains_str(string_map,100+31)==0);
  for(int64_t i=0;i<96;i++)if(i!=31)assert(swpl_map_get_str(string_map,100+i)==i+200);
  assert(swpl_map_get_str(string_map,4)==0&&swpl_exception_pending()==1);swpl_exception_clear();
  swpl_set_string(45,"TypeError");swpl_map_set(string_map,8,9);assert(swpl_exception_pending()==1&&swpl_exception_matches(45)==1);swpl_exception_clear();
  assert(swpl_map_remove(map,64)==1&&swpl_map_remove(map,64)==0);
  assert(swpl_map_len(map)==127&&swpl_map_contains(map,64)==0);
  for(int64_t i=0;i<128;i++)if(i!=64)assert(swpl_map_get(map,i)==i*3);
  void *collection_roots[]={list,map};SwplRootFrame collection_frame;swpl_gc_push_frame(&collection_frame,collection_roots,2);
  /* Collection roots retain objects held by native lists/maps, including nested containers. */
  SwplObject *list_child=swpl_object_alloc(&klass);assert(list_child);void *inner_list=swpl_list_new();void *outer_list=swpl_list_new();swpl_list_push(inner_list,(int64_t)(intptr_t)list_child);swpl_list_push(outer_list,(int64_t)(intptr_t)inner_list);
  void *outer_root[]={outer_list};SwplRootFrame outer_frame;swpl_gc_push_frame(&outer_frame,outer_root,1);swpl_gc_collect();assert(swpl_gc_live_objects()==1);swpl_gc_pop_frame(&outer_frame);swpl_gc_collect();assert(swpl_gc_live_objects()==0);
  SwplObject *map_child=swpl_object_alloc(&klass);assert(map_child);void *managed_map=swpl_map_new();swpl_map_set(managed_map,77,(int64_t)(intptr_t)map_child);
  void *map_root[]={managed_map};SwplRootFrame map_frame;swpl_gc_push_frame(&map_frame,map_root,1);swpl_gc_collect();assert(swpl_gc_live_objects()==1);swpl_gc_pop_frame(&map_frame);swpl_gc_collect();assert(swpl_gc_live_objects()==0);
  SwplObject *shared_child=swpl_object_alloc(&klass);void *unrooted_list=swpl_list_new();assert(shared_child&&unrooted_list);swpl_list_push(unrooted_list,(int64_t)(intptr_t)shared_child);void *shared_root[]={shared_child};SwplRootFrame shared_frame;swpl_gc_push_frame(&shared_frame,shared_root,1);swpl_gc_collect();assert(swpl_gc_live_objects()==1&&swpl_object_ref_count(shared_child)==1);swpl_gc_pop_frame(&shared_frame);swpl_gc_collect();assert(swpl_gc_live_objects()==0);
  /* Excessively deep native-container nesting defers collection and clears partial marks safely. */
  enum { NESTED_CONTAINERS=300 };void **nested_lists=(void**)calloc(NESTED_CONTAINERS,sizeof(void*));assert(nested_lists);for(size_t i=0;i<NESTED_CONTAINERS;i++)nested_lists[i]=swpl_list_new();SwplObject *deep_container_child=swpl_object_alloc(&klass);assert(deep_container_child);for(size_t i=0;i+1<NESTED_CONTAINERS;i++)swpl_list_push(nested_lists[i],(int64_t)(intptr_t)nested_lists[i+1]);swpl_list_push(nested_lists[NESTED_CONTAINERS-1],(int64_t)(intptr_t)deep_container_child);void *nested_root[]={nested_lists[0]};SwplRootFrame nested_frame;swpl_gc_push_frame(&nested_frame,nested_root,1);swpl_gc_collect();assert(swpl_gc_live_objects()==1);for(size_t i=0;i<NESTED_CONTAINERS;i++)(void)swpl_list_pop(nested_lists[i]);swpl_gc_collect();assert(swpl_gc_live_objects()==0);swpl_gc_pop_frame(&nested_frame);swpl_gc_collect();free(nested_lists);
  /* Dynamic scalar roots are compared against registries/heap addresses before any dereference. */
  void *dynamic_roots[]={(void*)(uintptr_t)42,(void*)(uintptr_t)UINT64_C(0xdeadbeef)};SwplRootFrame dynamic_frame;swpl_gc_push_frame(&dynamic_frame,dynamic_roots,2);swpl_gc_collect();assert(swpl_gc_live_objects()==0);swpl_gc_pop_frame(&dynamic_frame);
  /* Managed class fields can hold registered native containers whose values are traced. */
  const size_t container_offsets[]={0,sizeof(void*),2*sizeof(void*)};const SwplGcDescriptor container_desc={3,container_offsets};const SwplClass container_class={3,"Container",3*sizeof(void*),&container_desc,NULL,NULL};
  SwplObject *holder=swpl_object_alloc(&container_class);SwplObject *contained=swpl_object_alloc(&klass);SwplObject *map_contained=swpl_object_alloc(&klass);void *field_list=swpl_list_new();void *field_map=swpl_map_new();assert(holder&&contained&&map_contained&&field_list&&field_map);swpl_list_push(field_list,(int64_t)(intptr_t)contained);swpl_map_set(field_map,8,(int64_t)(intptr_t)map_contained);swpl_object_field_set(holder,0,(int64_t)(intptr_t)field_list);swpl_object_field_set(holder,sizeof(void*),(int64_t)(intptr_t)field_map);swpl_object_field_set(holder,2*sizeof(void*),42);
  void *holder_root[]={holder};SwplRootFrame holder_frame;swpl_gc_push_frame(&holder_frame,holder_root,1);swpl_gc_collect();assert(swpl_gc_live_objects()==3);swpl_gc_pop_frame(&holder_frame);swpl_gc_collect();assert(swpl_gc_live_objects()==0);
  /* Invalid collection operations raise language exceptions instead of aborting the process. */
  swpl_set_string(40,"IndexError");swpl_set_string(41,"KeyError");swpl_set_string(42,"OverflowError");swpl_set_string(43,"RuntimeError");swpl_set_string(44,"ValueError");
  swpl_set_string(45,"saved exception");swpl_set_string(47,"replacement exception");swpl_exception_raise(44,45);assert(swpl_exception_type()==44&&swpl_exception_message()==45);swpl_exception_clear();swpl_exception_restore_if_clear(44,45);assert(swpl_exception_type()==44&&swpl_exception_message()==45);swpl_exception_clear();swpl_exception_raise(42,47);swpl_exception_restore_if_clear(44,45);assert(swpl_exception_type()==42&&swpl_exception_message()==47);swpl_exception_clear();
  swpl_set_string(46,"NameError");assert(swpl_global_init(2)==1);assert(swpl_global_get(0)==0&&swpl_exception_pending()==1&&swpl_exception_matches(46)==1);swpl_exception_clear();
  assert(swpl_global_init(2)==0&&swpl_exception_pending()==1&&swpl_exception_matches(43)==1);swpl_exception_clear();
  swpl_global_set(0,42);assert(swpl_global_get(0)==42&&!swpl_exception_pending());
  SwplObject *global_root=swpl_object_alloc(&klass);assert(global_root);swpl_global_set(1,(int64_t)(intptr_t)global_root);swpl_gc_collect();assert(swpl_gc_live_objects()==1);
  swpl_global_set(1,0);swpl_gc_collect();assert(swpl_gc_live_objects()==0);
  assert(swpl_list_get(list,99)==0&&swpl_exception_pending()==1&&swpl_exception_matches(40)==1);swpl_exception_clear();
  assert(swpl_list_pop(NULL)==0&&swpl_exception_pending()==1);swpl_exception_clear();
  void *empty_list=swpl_list_new();assert(swpl_list_pop(empty_list)==0&&swpl_exception_pending()==1&&swpl_exception_matches(40)==1);swpl_exception_clear();
  assert(swpl_map_get(map,INT64_MIN)==0&&swpl_exception_pending()==1&&swpl_exception_matches(41)==1);swpl_exception_clear();
  assert(swpl_map_key_at(map,-1)==0&&swpl_exception_pending()==1&&swpl_exception_matches(40)==1);swpl_exception_clear();
  assert(swpl_abs_i64(INT64_MIN)==0&&swpl_exception_pending()==1&&swpl_exception_matches(42)==1);swpl_exception_clear();
  assert(swpl_string_concat_id(-100,-101)==-1&&swpl_exception_pending()==1&&swpl_exception_matches(43)==1);swpl_exception_clear();

  swpl_set_string(10,"logs/runtime-io-test.txt");swpl_set_string(11,"hello");
  assert(swpl_write_text_ids(10,11)==1);assert(swpl_file_exists_id(10)==1);
  assert(swpl_append_text_ids(10,11)==1);int64_t file_text=swpl_read_text_id(10);assert(file_text>=0&&swpl_str_len_id(file_text)==10);
  assert(swpl_remove_file_id(10)==1);assert(swpl_file_exists_id(10)==0);
  swpl_set_string(12,"SWPL_RUNTIME_ABI_TEST");swpl_set_string(13,"active");assert(swpl_env_set_ids(12,13)==1);int64_t env_value=swpl_env_get_id(12);assert(env_value>=0&&swpl_str_len_id(env_value)==6);
  assert(swpl_abs_i64(-9)==9&&swpl_min_i64(2,1)==1&&swpl_max_i64(2,1)==2);
  assert(swpl_floor_div_i64(7,3)==2&&swpl_floor_mod_i64(7,3)==1);
  assert(swpl_floor_div_i64(-7,3)==-3&&swpl_floor_mod_i64(-7,3)==2);
  assert(swpl_floor_div_i64(7,-3)==-3&&swpl_floor_mod_i64(7,-3)==-2);
  assert(swpl_floor_div_i64(-7,-3)==2&&swpl_floor_mod_i64(-7,-3)==-1);
  assert(swpl_floor_div_i64(1,0)==0&&swpl_exception_pending()==1);swpl_exception_clear();
  assert(swpl_floor_div_i64(INT64_MIN,-1)==0&&swpl_exception_pending()==1);swpl_exception_clear();
  int64_t wall_before=swpl_time_unix_ns(),mono_before=swpl_time_monotonic_ns();
  assert(wall_before>0&&mono_before>0&&swpl_os_getpid()>0);
  int64_t cwd=swpl_os_getcwd_id();assert(cwd>=0&&swpl_str_len_id(cwd)>0);
  swpl_set_string(30,"logs/swpl-runtime-dir-a");swpl_set_string(31,"logs/swpl-runtime-dir-b");
  assert(swpl_os_mkdir_id(30)==1&&swpl_os_rename_ids(30,31)==1);
#if defined(_WIN32)
  assert(_rmdir("logs/swpl-runtime-dir-b")==0);
#else
  assert(rmdir("logs/swpl-runtime-dir-b")==0);
#endif
  assert(swpl_time_sleep_ms(1)==1&&swpl_time_monotonic_ns()>=mono_before);
  assert(swpl_time_sleep_ms(-1)==0&&swpl_exception_pending()==1&&swpl_exception_matches(44)==1);swpl_exception_clear();
  swpl_set_string(150,"ValueError");swpl_set_string(151,"OverflowError");
  assert(swpl_pow_i64(2,10)==1024&&swpl_pow_i64(0,0)==1&&swpl_pow_i64(-2,3)==-8);
  assert(swpl_pow_i64(2,-1)==0&&swpl_exception_matches(150)==1);swpl_exception_clear();
  assert(swpl_pow_i64(INT64_MAX,2)==0&&swpl_exception_matches(151)==1);swpl_exception_clear();
  assert(swpl_pow_f64(9.0,0.5)==3.0);
  assert(swpl_pow_f64(-1.0,0.5)==0.0&&swpl_exception_matches(150)==1);swpl_exception_clear();
  assert(swpl_pow_f64(1.0e308,2.0)==0.0&&swpl_exception_matches(151)==1);swpl_exception_clear();
  assert(swpl_sqrt_f64(9.0)==3.0&&swpl_floor_i64_from_f64(2.9)==2&&swpl_ceil_i64_from_f64(2.1)==3);
  assert(swpl_abs_f64(-2.5)==2.5&&swpl_min_f64(1.0,2.0)==1.0&&swpl_max_f64(1.0,2.0)==2.0);
  /* Python-parity surface: case/strip/split/find families,
     %- and {}-formatting, int/float parsing, raw list ops, cross-
     representation map.update/list.extend, and enumerate/zip arity. */
  {
    const int64_t BIG=INT64_MAX/4;
    void *roots[12]={NULL};SwplRootFrame frame;swpl_gc_push_frame(&frame,roots,12);
    swpl_set_string(2055,"ValueError");swpl_set_string(2056,"OverflowError");swpl_set_string(2057,"TypeError");
    /* case mapping */
    swpl_set_string(2000,"Hello World");swpl_set_string(2001,"HELLO WORLD");swpl_set_string(2002,"hello world");swpl_set_string(2003,"hELLO wORLD");swpl_set_string(2004,"Hello world");
    assert(swpl_string_equal_id(swpl_str_upper_id(2000),2001)==1);
    assert(swpl_string_equal_id(swpl_str_lower_id(2000),2002)==1);
    assert(swpl_string_equal_id(swpl_str_title_id(2002),2000)==1);
    assert(swpl_string_equal_id(swpl_str_capitalize_id(2003),2004)==1);
    /* strip family */
    swpl_set_string(2005,"  hi  ");swpl_set_string(2006,"hi");swpl_set_string(2007,"hi  ");swpl_set_string(2008,"  hi");
    assert(swpl_string_equal_id(swpl_str_strip_id(2005),2006)==1);
    assert(swpl_string_equal_id(swpl_str_lstrip_id(2005),2007)==1);
    assert(swpl_string_equal_id(swpl_str_rstrip_id(2005),2008)==1);
    swpl_set_string(2009,"xyxhixyx");swpl_set_string(2011,"xy");
    assert(swpl_string_equal_id(swpl_str_strip_chars_id(2009,2011),2006)==1);
    /* whitespace / separator splits with maxsplit */
    swpl_set_string(2020,"a  b\tc");swpl_set_string(2021,"a");swpl_set_string(2022,"b");swpl_set_string(2023,"c");
    void *parts=swpl_str_split_ws_id(2020,-1);roots[0]=parts;assert(parts&&swpl_list_len(parts)==3);
    assert(swpl_string_equal_id(swpl_list_get(parts,0),2021)==1&&swpl_string_equal_id(swpl_list_get(parts,2),2023)==1);
    swpl_set_string(2024,"a b c");swpl_set_string(2025,"b c");swpl_set_string(2026,"a b");
    parts=swpl_str_split_ws_id(2024,1);roots[1]=parts;assert(swpl_list_len(parts)==2&&swpl_string_equal_id(swpl_list_get(parts,1),2025)==1);
    parts=swpl_str_rsplit_ws_id(2024,1);roots[2]=parts;assert(swpl_list_len(parts)==2&&swpl_string_equal_id(swpl_list_get(parts,0),2026)==1);
    swpl_set_string(2030,"a=b=c");swpl_set_string(2031,"=");swpl_set_string(2032,"b=c");swpl_set_string(2033,"a=b");
    parts=swpl_str_split_max_id(2030,2031,1);roots[3]=parts;assert(swpl_list_len(parts)==2&&swpl_string_equal_id(swpl_list_get(parts,1),2032)==1);
    parts=swpl_str_rsplit_sep_id(2030,2031,1);roots[4]=parts;assert(swpl_list_len(parts)==2&&swpl_string_equal_id(swpl_list_get(parts,0),2033)==1);
    /* splitlines */
    swpl_set_string(2040,"one\ntwo\r\nthree");swpl_set_string(2041,"one");swpl_set_string(2043,"one\n");
    parts=swpl_str_splitlines_id(2040,0);roots[5]=parts;assert(swpl_list_len(parts)==3&&swpl_string_equal_id(swpl_list_get(parts,0),2041)==1);
    parts=swpl_str_splitlines_id(2040,1);roots[6]=parts;assert(swpl_list_len(parts)==3&&swpl_string_equal_id(swpl_list_get(parts,0),2043)==1);
    /* find family: codepoint indexes, negative bounds, empty needle, errors */
    swpl_set_string(2050,"h\xc3\xa9llo h\xc3\xa9llo");swpl_set_string(2051,"llo");swpl_set_string(2052,"l");swpl_set_string(2053,"o");swpl_set_string(2054,"zzz");
    assert(swpl_str_find_id(2050,2051,0,BIG)==2&&swpl_str_rfind_id(2050,2051,0,BIG)==8);
    assert(swpl_str_sub_index_id(2050,2051,0,BIG)==2&&swpl_str_sub_rindex_id(2050,2051,0,BIG)==8);
    assert(swpl_str_count_id(2050,2052,0,BIG)==4&&swpl_str_count_id(2050,2051,0,BIG)==2);
    assert(swpl_str_find_id(2050,2052,4,BIG)==8&&swpl_str_find_id(2050,2052,0,2)==-1);
    assert(swpl_str_find_id(2050,2053,-1,BIG)==10);
    assert(swpl_str_sub_index_id(2050,2054,0,BIG)==-1&&swpl_exception_matches(2055)==1);swpl_exception_clear();
    swpl_set_string(2058,"abc");swpl_set_string(2059,"");
    assert(swpl_str_count_id(2058,2059,0,BIG)==4&&swpl_str_find_id(2058,2059,2,BIG)==2);
    /* startswith/endswith over a list of prefixes/suffixes, removeprefix/suffix */
    swpl_set_string(2060,"hello");
    void *prefixes=swpl_list_new();roots[7]=prefixes;swpl_set_string(2061,"x");swpl_set_string(2062,"he");swpl_list_push(prefixes,2061);swpl_list_push(prefixes,2062);
    assert(swpl_str_starts_with_list_id(2060,prefixes,0)==1);
    void *suffixes=swpl_list_new();roots[8]=suffixes;swpl_set_string(2063,"lo");swpl_set_string(2064,"y");swpl_list_push(suffixes,2064);swpl_list_push(suffixes,2063);
    assert(swpl_str_ends_with_list_id(2060,suffixes,0)==1&&swpl_str_ends_with_list_id(2060,prefixes,0)==0);
    swpl_set_string(2065,"he");swpl_set_string(2066,"llo");
    assert(swpl_string_equal_id(swpl_str_removeprefix_id(2060,2065),2066)==1);
    swpl_set_string(2067,"hel");assert(swpl_string_equal_id(swpl_str_removesuffix_id(2060,2063),2067)==1);
    assert(swpl_string_equal_id(swpl_str_removeprefix_id(2060,2064),2060)==1);
    /* replace with count, including empty-old insertion */
    swpl_set_string(2070,"aaa");swpl_set_string(2071,"a");swpl_set_string(2072,"b");swpl_set_string(2073,"bba");
    int64_t replaced2=swpl_str_replace_count_ids(2070,2071,2072,2);assert(swpl_string_equal_id(replaced2,2073)==1);
    swpl_set_string(2074,"ab");swpl_set_string(2075,"");swpl_set_string(2076,"-");swpl_set_string(2077,"-a-b");
    int64_t replaced3=swpl_str_replace_count_ids(2074,2075,2076,2);assert(swpl_string_equal_id(replaced3,2077)==1);
    /* raw list operations */
    void *nums=swpl_list_new();roots[9]=nums;swpl_list_push(nums,10);swpl_list_push(nums,20);swpl_list_push(nums,30);
    void *nums_copy=swpl_list_copy_raw(nums);roots[10]=nums_copy;assert(nums_copy&&swpl_list_len(nums_copy)==3&&swpl_list_get(nums_copy,1)==20);
    assert(swpl_list_pop_at(nums,-1)==30&&swpl_list_len(nums)==2);
    swpl_list_insert_at(nums,99,40);assert(swpl_list_get(nums,2)==40);
    swpl_list_insert_at(nums,-99,5);assert(swpl_list_get(nums,0)==5&&swpl_list_len(nums)==4);
    assert(swpl_list_remove_raw(nums,20,0)==0&&swpl_list_len(nums)==3);
    assert(swpl_list_index_raw(nums,40,0,0,BIG)==2&&swpl_list_count_raw(nums,5,0)==1);
    assert(swpl_list_remove_raw(nums,20,0)==0&&swpl_exception_matches(2055)==1);swpl_exception_clear();
    swpl_list_reverse_inplace(nums);assert(swpl_list_get(nums,0)==40&&swpl_list_get(nums,2)==5);
    swpl_list_sort_inplace(nums,0,0);assert(swpl_list_get(nums,0)==5&&swpl_list_get(nums,2)==40);
    swpl_list_sort_inplace(nums,0,1);assert(swpl_list_get(nums,0)==40&&swpl_list_get(nums,2)==5);
    void *words=swpl_list_new();roots[11]=words;swpl_set_string(2080,"banana");swpl_set_string(2081,"apple");swpl_set_string(2082,"cherry");
    swpl_list_push(words,2080);swpl_list_push(words,2081);swpl_list_push(words,2082);
    swpl_list_sort_inplace(words,2,0);assert(swpl_string_equal_id(swpl_list_get(words,0),2081)==1&&swpl_string_equal_id(swpl_list_get(words,2),2082)==1);
    swpl_list_clear_raw(words);assert(swpl_list_len(words)==0);
    /* cross-representation copies: Map<str,str> -> Map<str,any> and back,
       List<str> -> List<any> and boxed ints -> raw ints, int -> float */
    void *src_map=swpl_map_new();swpl_set_string(2083,"k");swpl_set_string(2084,"v1");swpl_map_set_str(src_map,2083,2084);
    void *dst_any_map=swpl_map_new();swpl_map_update_mode(dst_any_map,src_map,1,4,0);
    int64_t boxed_value=swpl_map_get_str(dst_any_map,2083);assert(swpl_any_tag(boxed_value)==4&&swpl_any_unbox(boxed_value,4)==2084);
    void *src_any_map=swpl_map_new();swpl_map_set_str(src_any_map,2083,swpl_any_box(1,41));
    void *dst_raw_map=swpl_map_new();swpl_map_update_mode(dst_raw_map,src_any_map,2,0,1);
    assert(swpl_map_get_str(dst_raw_map,2083)==41);
    void *src_int_map=swpl_map_new();swpl_map_set_str(src_int_map,2083,3);
    void *dst_float_map=swpl_map_new();swpl_map_update_mode(dst_float_map,src_int_map,3,1,2);
    {double widened;int64_t bits=swpl_map_get_str(dst_float_map,2083);memcpy(&widened,&bits,sizeof(widened));assert(widened==3.0);}
    swpl_set_string(2085,"one");swpl_set_string(2086,"two");
    void *str_items=swpl_list_new();swpl_list_push(str_items,2085);swpl_list_push(str_items,2086);
    void *any_items=swpl_list_new();swpl_list_push(any_items,swpl_any_box(1,1));
    swpl_list_extend_mode(any_items,str_items,1,4,0);assert(swpl_list_len(any_items)==3);
    {int64_t item=swpl_list_get(any_items,1);assert(swpl_any_tag(item)==4&&swpl_any_unbox(item,4)==2085);}
    void *boxed_items=swpl_list_new();swpl_list_push(boxed_items,swpl_any_box(1,5));swpl_list_push(boxed_items,swpl_any_box(1,6));
    void *raw_items=swpl_list_new();swpl_list_extend_mode(raw_items,boxed_items,2,0,1);
    assert(swpl_list_len(raw_items)==2&&swpl_list_get(raw_items,0)==5&&swpl_list_get(raw_items,1)==6);
    void *float_items=swpl_list_new();swpl_list_extend_mode(float_items,raw_items,3,1,2);
    {double widened;int64_t bits=swpl_list_get(float_items,1);memcpy(&widened,&bits,sizeof(widened));assert(widened==6.0);}
    /* {}-formatting over boxed positional/kwarg lists */
    swpl_set_string(2100,"{0} + {1} = {2}");swpl_set_string(2101,"a");
    void *fmt_args=swpl_list_new();swpl_list_push(fmt_args,swpl_any_box(4,2101));swpl_list_push(fmt_args,swpl_any_box(1,2));swpl_list_push(fmt_args,swpl_any_box(1,5));
    void *fmt_kwargs=swpl_list_new();
    int64_t formatted=swpl_str_format_any_list(2100,fmt_args,fmt_kwargs);
    swpl_set_string(2102,"a + 2 = 5");assert(swpl_string_equal_id(formatted,2102)==1);
    swpl_set_string(2103,"{greet}, {who}!");swpl_set_string(2104,"greet");swpl_set_string(2105,"hi");swpl_set_string(2106,"who");swpl_set_string(2107,"bob");swpl_set_string(2108,"hi, bob!");
    void *fmt_args2=swpl_list_new();void *fmt_kwargs2=swpl_list_new();
    swpl_list_push(fmt_kwargs2,2104);swpl_list_push(fmt_kwargs2,swpl_any_box(4,2105));
    swpl_list_push(fmt_kwargs2,2106);swpl_list_push(fmt_kwargs2,swpl_any_box(4,2107));
    formatted=swpl_str_format_any_list(2103,fmt_args2,fmt_kwargs2);assert(swpl_string_equal_id(formatted,2108)==1);
    swpl_set_string(2109,"{} {}");swpl_set_string(2110,"x");swpl_set_string(2111,"y");swpl_set_string(2112,"x y");
    void *fmt_args3=swpl_list_new();swpl_list_push(fmt_args3,swpl_any_box(4,2110));swpl_list_push(fmt_args3,swpl_any_box(4,2111));
    formatted=swpl_str_format_any_list(2109,fmt_args3,fmt_kwargs);assert(swpl_string_equal_id(formatted,2112)==1);
    /* %-formatting: boxed-any tuple, single value, and arity errors */
    swpl_set_string(2120,"%s=%d");swpl_set_string(2121,"k");
    void *pct_args=swpl_list_new();swpl_list_push(pct_args,swpl_any_box(4,2121));swpl_list_push(pct_args,swpl_any_box(1,5));
    int64_t pct=swpl_percent_format_list(2120,pct_args,0);swpl_set_string(2122,"k=5");assert(swpl_string_equal_id(pct,2122)==1);
    swpl_set_string(2123,"%s!");swpl_set_string(2124,"hi");
    pct=swpl_percent_format_any(2123,swpl_any_box(4,2124));swpl_set_string(2125,"hi!");assert(swpl_string_equal_id(pct,2125)==1);
    swpl_set_string(2126,"%s %s");
    void *pct_one=swpl_list_new();swpl_list_push(pct_one,swpl_any_box(4,2121));
    pct=swpl_percent_format_list(2126,pct_one,0);assert(pct==-1&&swpl_exception_matches(2057)==1);swpl_exception_clear();
    pct=swpl_percent_format_list(2123,pct_args,0);assert(pct==-1&&swpl_exception_matches(2057)==1);swpl_exception_clear();
    /* Python-exact int()/float() parsing */
    swpl_set_string(2130,"0x1F");assert(swpl_str_to_int_base_id(2130,0)==31);
    swpl_set_string(2138,"0b101");assert(swpl_str_to_int_base_id(2138,0)==5);
    swpl_set_string(2131,"1_000");assert(swpl_str_to_int_base_id(2131,10)==1000);
    swpl_set_string(2133,"  +42  ");assert(swpl_str_to_int_base_id(2133,10)==42);
    swpl_set_string(2132,"012");assert(swpl_str_to_int_base_id(2132,0)==0&&swpl_exception_matches(2055)==1);swpl_exception_clear();
    swpl_set_string(2134,"99999999999999999999999999");assert(swpl_str_to_int_base_id(2134,10)==0&&swpl_exception_matches(2056)==1);swpl_exception_clear();
    swpl_set_string(2135,"1e3");assert(swpl_str_to_float(2135)==1000.0);
    swpl_set_string(2136,"1_0.5");assert(swpl_str_to_float(2136)==10.5);
    swpl_set_string(2137,"1__0");(void)swpl_str_to_float(2137);assert(swpl_exception_matches(2055)==1);swpl_exception_clear();
    /* enumerate/zip C signatures (start/strict parameters) */
    void *enum_src=swpl_list_new();swpl_list_push(enum_src,10);swpl_list_push(enum_src,20);
    void *enum_out=swpl_enumerate_list(enum_src,0,5);assert(enum_out&&swpl_list_len(enum_out)==2);
    {void *pair=(void*)(uintptr_t)swpl_list_get(enum_out,1);assert(pair&&swpl_list_len(pair)==2);
     assert(swpl_any_unbox(swpl_list_get(pair,0),1)==6&&swpl_any_unbox(swpl_list_get(pair,1),1)==20);}
    void *zip_a=swpl_list_new();swpl_list_push(zip_a,1);swpl_list_push(zip_a,2);
    void *zip_b=swpl_list_new();swpl_list_push(zip_b,9);
    void *zip_out=swpl_zip_lists(zip_a,zip_b,0,0,0);assert(zip_out&&swpl_list_len(zip_out)==1);
    zip_out=swpl_zip_lists(zip_a,zip_b,0,0,1);assert(zip_out&&swpl_list_len(zip_out)==0&&swpl_exception_matches(2055)==1);swpl_exception_clear();
    swpl_gc_pop_frame(&frame);
  }
  swpl_gc_pop_frame(&collection_frame);
  puts("runtime ABI, class metadata, exception unwinding, precise GC roots, native collections, split/join/replace, managed text files, binary TCP, UDP, timeouts, floor division/modulo, file/environment/OS/time services, python-parity str/list/format/parse surface: OK");
  return 0;
}
