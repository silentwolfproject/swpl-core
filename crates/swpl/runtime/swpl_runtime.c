#if !defined(_WIN32)
#define _POSIX_C_SOURCE 200809L
#define _XOPEN_SOURCE 700
#define _DEFAULT_SOURCE 1
#define _DARWIN_C_SOURCE 1
#endif
#if defined(SWPL_WITH_OPENSSL)
#include <openssl/err.h>
#include <openssl/ssl.h>
#endif
#if defined(SWPL_WITH_LIBCURL)
#include <curl/curl.h>
#endif
#define _POSIX_C_SOURCE 200809L
#include "swpl_runtime.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <inttypes.h>
#include <limits.h>
#include <stdbool.h>
#include <math.h>
#include <setjmp.h>
#include <ctype.h>
#if !defined(_WIN32)
#include <regex.h>
#include <dirent.h>
#endif
#include <time.h>
#include <errno.h>
#include <sys/stat.h>
#if defined(_WIN32)
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <direct.h>
#include <process.h>
#include <io.h>
#include <fcntl.h>
typedef SOCKET SwplSocket;
#define SWPL_INVALID_SOCKET INVALID_SOCKET
#else
#include <unistd.h>
#include <sys/types.h>
/* pthread declarations (e.g. pthread_getcpuclockid) are used directly
   below, not only by the pthread coroutine backend. */
#include <pthread.h>
/* Coroutines use ucontext on POSIX, except on Apple platforms (where
 * getcontext/makecontext/swapcontext are deprecated since macOS 10.6 and
 * unavailable on arm64) and on Android (where bionic does not provide
 * them). There a dedicated pthread per coroutine (with a mutex/cond
 * handshake) provides the same stackful switching; only one side runs at
 * a time, so the cooperative semantics are unchanged. The
 * SWPL_CORO_PTHREAD macro selects that backend and can be forced with
 * -DSWPL_CORO_PTHREAD for testing on other POSIX hosts. */
#if defined(__APPLE__) || defined(__ANDROID__)
#define SWPL_CORO_PTHREAD 1
#endif
#if defined(SWPL_CORO_PTHREAD)
#include <pthread.h>
#else
#include <ucontext.h>
#endif
#include <sys/socket.h>
#include <netdb.h>
#include <arpa/inet.h>
#include <netinet/tcp.h>
#include <sys/time.h>
#include <signal.h>
#include <fcntl.h>
#include <sys/select.h>
#include <sys/wait.h>
#include <sys/mman.h>
#if !defined(MAP_ANONYMOUS) && defined(MAP_ANON)
#define MAP_ANONYMOUS MAP_ANON
#endif
typedef int SwplSocket;
#define SWPL_INVALID_SOCKET (-1)
#endif
#if defined(_WIN32)
#ifndef S_ISDIR
#define S_ISDIR(mode) (((mode) & _S_IFMT) == _S_IFDIR)
#endif
#ifndef S_ISREG
#define S_ISREG(mode) (((mode) & _S_IFMT) == _S_IFREG)
#endif
#endif

/* Hot-path helpers stay inlined even in -O0 debug builds so the runtime is
 * not interpreter-slow by default; optimizing builds (-O2/-O3) inline the
 * small static helpers on their own. */
#if defined(__GNUC__)||defined(__clang__)
#define SWPL_ALWAYS_INLINE __attribute__((always_inline)) inline
#elif defined(_MSC_VER)
#define SWPL_ALWAYS_INLINE __forceinline
#else
#define SWPL_ALWAYS_INLINE inline
#endif

struct SwplObject { const SwplClass *klass; struct SwplObject *next; size_t ref_count; unsigned char marked; max_align_t alignment; unsigned char payload[]; };
typedef struct StringEntry { int64_t id; const char *value; uint64_t hash; unsigned char owns_value; struct StringEntry *next; } StringEntry;
/* StringEntry arena: entries live as long as every other interned
 * string (process lifetime, freed only at shutdown), so bump
 * allocation from blocks replaces one malloc per interned string. */
typedef struct SwplStringEntryBlock { struct SwplStringEntryBlock *next; StringEntry entries[4096]; } SwplStringEntryBlock;
static SwplStringEntryBlock *swpl_string_entry_blocks; static size_t swpl_string_entry_block_used;
static StringEntry *swpl_string_entry_new(void){
  if(!swpl_string_entry_blocks||swpl_string_entry_block_used>=4096){
    SwplStringEntryBlock *b=(SwplStringEntryBlock*)malloc(sizeof(*b));if(!b)return NULL;
    b->next=swpl_string_entry_blocks;swpl_string_entry_blocks=b;swpl_string_entry_block_used=0;
  }
  return &swpl_string_entry_blocks->entries[swpl_string_entry_block_used++];
}
typedef struct SwplNativeList { int64_t *items; size_t len,cap; uint64_t magic; unsigned char marked,elem_kind,is_tuple; struct SwplNativeList *next; } SwplNativeList;
typedef struct SwplMapEntry { int64_t key,value; unsigned char used; } SwplMapEntry;
typedef struct SwplNativeMap { SwplMapEntry *entries; size_t len,cap; uint64_t magic; unsigned char marked,key_kind,value_kind; struct SwplNativeMap *next; } SwplNativeMap;
typedef struct SwplAnyValue { int64_t tag,payload; uint64_t magic; unsigned char marked; struct SwplAnyValue *next; } SwplAnyValue;
typedef struct SwplFileHandle { int64_t id; FILE *stream; struct SwplFileHandle *next; } SwplFileHandle;
typedef struct SwplTcpHandle {
  int64_t id; SwplSocket socket; char peer_host[128]; int64_t peer_port;
#if defined(SWPL_WITH_OPENSSL)
  SSL_CTX *tls_context; SSL *tls_session;
#endif
  /* HTTP keep-alive: bytes read past the end of one framed response
   * (trailers/pipelined data) are kept here and drained before the
   * next recv on a reused connection; freed on close/shutdown. */
  unsigned char *http_leftover; size_t http_leftover_len,http_leftover_cap;
  struct SwplTcpHandle *next;
} SwplTcpHandle;
/* Idle HTTP/1.1 connections kept for reuse (like Python urllib3's
 * connection pool behind requests.Session): avoids a fresh TCP+TLS
 * handshake per request, which dominated multi-page scrapers. */
typedef struct SwplHttpPoolEntry {
  int64_t handle_id; char host[256]; int64_t port; int secure; char *ca_file;
  struct SwplHttpPoolEntry *next;
} SwplHttpPoolEntry;
static SwplHttpPoolEntry *swpl_http_pool;
#if defined(SWPL_WITH_LIBCURL)
static CURL *swpl_curl_cached_handle;
static char *swpl_curl_cached_origin;
static void swpl_http_curl_shutdown(void){
  if(swpl_curl_cached_handle)curl_easy_cleanup(swpl_curl_cached_handle);
  swpl_curl_cached_handle=NULL;free(swpl_curl_cached_origin);swpl_curl_cached_origin=NULL;
}
#else
static void swpl_http_curl_shutdown(void){}
#endif
static void swpl_http_pool_forget(int64_t handle_id){
  SwplHttpPoolEntry **link=&swpl_http_pool;
  while(*link){
    if((*link)->handle_id==handle_id){SwplHttpPoolEntry*dead=*link;*link=dead->next;free(dead->ca_file);free(dead);return;}
    link=&(*link)->next;
  }
}
static SwplNativeList *swpl_lists;
static SwplNativeMap *swpl_maps;
static SwplAnyValue *swpl_any_values;
static SwplFileHandle *swpl_files;
typedef struct SwplWsHandle {
  int64_t id;
  int64_t tcp_id;
  int is_client;
  int closed;
  int close_code;
  unsigned char *inbuf; size_t in_len,in_cap;
  unsigned char *msg; size_t msg_len,msg_cap; int msg_opcode; int has_msg;
  unsigned char *frag; size_t frag_len,frag_cap; int frag_opcode;
  struct SwplWsHandle *next;
} SwplWsHandle;
static SwplWsHandle *swpl_ws_handles;
static SwplTcpHandle *swpl_tcp_handles;
#if defined(_WIN32)
static int swpl_winsock_started;
#endif
typedef struct SwplRegisteredClass {
  SwplClass klass; SwplGcDescriptor descriptor; SwplVTable vtable;
  size_t *pointer_offsets; char *name; char **method_names; SwplMethod *methods;
  struct SwplRegisteredClass *next;
} SwplRegisteredClass;
static SwplRegisteredClass *registered_classes;
static SwplObject *heap_head; static SwplRootFrame *root_top; static StringEntry *strings;
static const char **string_by_id; static size_t string_by_id_cap;
/* Parallel length caches indexed like `string_by_id`: byte length is
 * recorded at intern time (one SIMD strlen), codepoint length lazily on
 * first use (-1 = unknown). Without these, every `len(s)` and `s[i]`
 * rescanned the whole string counting UTF-8 codepoints, making loops
 * over long strings accidentally quadratic. */
static size_t *string_bytelen_by_id;
static int64_t *string_cplen_by_id;
/* Cached full content hash per string id (0 = unknown): map keys rehash
 * on every lookup/rehash otherwise, which for short keys costs more
 * than the probe itself. Filled at registration (hash already computed
 * for interning) and lazily by map hashing. */
static uint64_t *string_hash_by_id; static size_t string_hash_by_id_cap;
/* Inline intern slots: probing touches one contiguous array instead of
 * chasing malloc'd StringEntry pointers, which made each probe a cache
 * miss on heap-scattered entries. value==NULL marks an empty slot. */
typedef struct SwplInternSlot { const char *value; uint32_t hash; int32_t id; } SwplInternSlot;
static SwplInternSlot *string_hash; static size_t string_hash_cap, string_hash_count;
/* Bounded interning: once the table holds this many strings, runtime
 * stores stop probing/inserting and just append (like CPython, which
 * never interns runtime strings). All string equality is content-based
 * (swpl_string_equal_id, map key fallback strcmp, set strcmp), so
 * duplicate content under different ids stays correct everywhere; the
 * table only buys identity sharing for the first LIMIT strings, which
 * covers literals and dedup-heavy phases (e.g. JSON keys). Probing a
 * multi-MB table per constructed string otherwise costs one DRAM
 * round-trip per string forever. */
#define SWPL_INTERN_LIMIT 65536
static int64_t *global_values; static unsigned char *global_initialized; static size_t global_count; static unsigned char global_storage_initialized;
static size_t live_count, allocated_bytes, next_gc=1024u*1024u; static int64_t next_string_id, next_file_id=1,next_tcp_id=1;
static SwplObject *swpl_find_heap_object(const void *candidate);
static SwplNativeList *swpl_find_native_list(const void *candidate);
static SwplNativeMap *swpl_find_native_map(const void *candidate);
static SwplAnyValue *swpl_find_any_value(const void *candidate);
/* O(1) pointer indexes over the heap/list/map/any registries above. The
 * linked lists stay authoritative for iteration (GC sweep, shutdown); the
 * open-addressing sets only accelerate identity lookups, which otherwise
 * degrade to O(n) scans (and O(n^2) over a run) because entries are never
 * unlinked when they become unreachable. `complete` starts at 1 and is
 * latched to 0 only if an index allocation ever fails, in which case
 * lookups fall back to the linear scan so behaviour stays correct. */
typedef struct SwplPtrSet {
  const void **slots; size_t cap; size_t len; size_t used; int complete;
} SwplPtrSet;
static SwplPtrSet swpl_object_index={NULL,0,0,0,1};
/* Lists/maps are validated by arena-block range + magic stamp (see
 * SWPL_ARENA_BLOCKS below), so no pointer-set indexes are kept. */
/* Any-values are validated by arena-block range + magic stamp (see
 * swpl_any_alloc below), so no pointer-set index is kept for them. */
static int swpl_ptrset_contains(const SwplPtrSet *set,const void *ptr);
static void swpl_ptrset_insert(SwplPtrSet *set,const void *ptr);
static void swpl_ptrset_remove(SwplPtrSet *set,const void *ptr);
static int swpl_process_argc; static char **swpl_process_argv;
static const char *swpl_runtime_version="SWPL unknown";
#if defined(_MSC_VER)
#define SWPL_THREAD_LOCAL __declspec(thread)
#else
#define SWPL_THREAD_LOCAL _Thread_local
#endif
static SWPL_THREAD_LOCAL int64_t swpl_current_exception_type=-1;
static SWPL_THREAD_LOCAL int64_t swpl_current_exception_message=-1;
/* A handler lives in an active C trampoline frame.  Generated SWPL frames are
 * invoked below that frame, so longjmp has a live, well-defined target. */
typedef struct SwplExceptionHandler {
  jmp_buf target;
  struct SwplExceptionHandler *previous;
  SwplRootFrame *saved_roots;
} SwplExceptionHandler;
static SWPL_THREAD_LOCAL SwplExceptionHandler *swpl_exception_handler_top;
static void swpl_runtime_shutdown(void);
static const char *swpl_string_lookup(int64_t id);
static int64_t swpl_string_store_owned(char *value);
static int64_t swpl_string_store_owned_len(char *value,size_t length);
static int64_t swpl_string_store_borrowed_len(const char *value,size_t length);
static int swpl_shutdown_registered;
static void swpl_register_shutdown(void){if(!swpl_shutdown_registered){if(atexit(swpl_runtime_shutdown)!=0){fputs("SWPL runtime shutdown registration failed\n",stderr);abort();}swpl_shutdown_registered=1;}}
uint32_t swpl_runtime_abi_version(void){return SWPL_ABI_VERSION;}
int64_t swpl_global_init(int64_t count){if(global_storage_initialized){swpl_exception_raise_named("RuntimeError","global storage is already initialized");return 0;}if(count<0||(uint64_t)count>SIZE_MAX/sizeof(int64_t)){swpl_exception_raise_named("OverflowError","global storage size overflow");return 0;}int64_t*values=(int64_t*)calloc((size_t)count,sizeof(int64_t));unsigned char*initialized=(unsigned char*)calloc((size_t)count,sizeof(unsigned char));if(count&&(!values||!initialized)){free(values);free(initialized);swpl_exception_raise_named("MemoryError","unable to allocate global storage");return 0;}global_values=values;global_initialized=initialized;global_count=(size_t)count;global_storage_initialized=1;return 1;}
int64_t swpl_global_get(int64_t index){if(index<0||(uint64_t)index>=global_count){swpl_exception_raise_named("RuntimeError","invalid global storage index");return 0;}if(!global_initialized[index]){swpl_exception_raise_named("NameError","global read before initialization");return 0;}return global_values[index];}
void swpl_global_set(int64_t index,int64_t value){if(index<0||(uint64_t)index>=global_count){swpl_exception_raise_named("RuntimeError","invalid global storage index");return;}int64_t old=global_values[index];if(global_initialized[index]&&old!=value){SwplObject*previous=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)old);if(previous&&previous->ref_count)previous->ref_count--;}if(!global_initialized[index]||old!=value){SwplObject*next=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)value);if(next&&!swpl_object_retain(next))return;}global_values[index]=value;global_initialized[index]=1;}
void swpl_print_i64(int64_t v){printf("%" PRId64 "\n",v);}
/* Python print(True) == "True" (bool_to_str already used True/False). */
void swpl_print_bool(int64_t v){puts(v?"True":"False");}
int64_t swpl_float_to_str_id(double value);
static int swpl_string_index_reserve(int64_t id){if(id<0)return 0;if((uint64_t)id<string_by_id_cap)return 1;size_t need=(size_t)id+1;size_t cap=string_by_id_cap?string_by_id_cap:1024;while(cap<need){if(cap>SIZE_MAX/2){cap=need;break;}cap*=2;}const char**next=(const char**)malloc(cap*sizeof(*next));size_t*next_len=(size_t*)malloc(cap*sizeof(*next_len));int64_t*next_cp=(int64_t*)malloc(cap*sizeof(*next_cp));if(!next||!next_len||!next_cp){free((void*)next);free(next_len);free(next_cp);return 0;}if(string_by_id)memcpy(next,string_by_id,string_by_id_cap*sizeof(*next));if(string_bytelen_by_id)memcpy(next_len,string_bytelen_by_id,string_by_id_cap*sizeof(*next_len));if(string_cplen_by_id)memcpy(next_cp,string_cplen_by_id,string_by_id_cap*sizeof(*next_cp));for(size_t i=string_by_id_cap;i<cap;i++){next[i]=NULL;next_len[i]=0;next_cp[i]=-1;}free((void*)string_by_id);free(string_bytelen_by_id);free(string_cplen_by_id);string_by_id=next;string_bytelen_by_id=next_len;string_cplen_by_id=next_cp;string_by_id_cap=cap;return 1;}
static void swpl_string_index_set_len(int64_t id,const char*value,size_t length){
  /* Fast path: id already inside the grown index (the common case). */
  if(id>=0&&(uint64_t)id<string_by_id_cap){string_by_id[(size_t)id]=value;string_bytelen_by_id[(size_t)id]=length;string_cplen_by_id[(size_t)id]=-1;return;}
  if(swpl_string_index_reserve(id)){string_by_id[(size_t)id]=value;string_bytelen_by_id[(size_t)id]=length;string_cplen_by_id[(size_t)id]=-1;}
}
static void swpl_string_index_set(int64_t id,const char*value){swpl_string_index_set_len(id,value,strlen(value));}
static size_t swpl_cached_bytelen(int64_t id,const char*s){return id>=0&&(uint64_t)id<string_by_id_cap?string_bytelen_by_id[(size_t)id]:strlen(s);}
static int swpl_string_hash_cache_reserve(int64_t id){
  if(id<0)return 0;
  if((uint64_t)id<string_hash_by_id_cap)return 1;
  size_t need=(size_t)id+1,cap=string_hash_by_id_cap?string_hash_by_id_cap:1024;
  while(cap<need){if(cap>SIZE_MAX/2){cap=need;break;}cap*=2;}
  uint64_t *next=(uint64_t*)calloc(cap,sizeof(*next));if(!next)return 0;
  if(string_hash_by_id)memcpy(next,string_hash_by_id,string_hash_by_id_cap*sizeof(*next));
  free(string_hash_by_id);string_hash_by_id=next;string_hash_by_id_cap=cap;return 1;
}
/* Record `h` for `id` only while the by-id index still points at
 * `value` (guards against id re-registration making the cache stale). */
static void swpl_string_cache_hash(int64_t id,const char*value,uint64_t h){
  if(id<0||!value)return;
  if((uint64_t)id>=string_by_id_cap||string_by_id[(size_t)id]!=value)return;
  /* Fast path: hash cache already covers this id. */
  if((uint64_t)id<string_hash_by_id_cap){string_hash_by_id[(size_t)id]=h;return;}
  if(swpl_string_hash_cache_reserve(id))string_hash_by_id[(size_t)id]=h;
}
/* Content-addressed intern index: identical runtime strings share one
 * entry, so long-running programs that repeatedly build/parse the same
 * text (JSON keys, repeated concatenations) do not leak a fresh copy per
 * occurrence. Entries are never removed (ids stay valid for the process),
 * so this is a pure deduplication win with no lifetime change. */
/* Word-at-a-time FNV-1a (8 bytes per multiply instead of one serial
 * multiply per byte) plus a splitmix-style finalizer. The finalizer is
 * what keeps sequential keys ("key0", "key1", ..., JSON keys) spread
 * over the low bits used as table masks: raw FNV's high bits cluster
 * badly for strings differing only in a suffix, turning probes into
 * long chains. Internal-only hash: every site goes through here. */
static uint64_t swpl_string_hash_of_len(const char *s,size_t length){
  const unsigned char *p=(const unsigned char*)s;
  uint64_t h=UINT64_C(14695981039346656037)^((uint64_t)length*UINT64_C(0x9e3779b97f4a7c15));
  while(length>=8){
    uint64_t word;memcpy(&word,p,8);
    h^=word;h*=UINT64_C(1099511628211);p+=8;length-=8;
  }
  if(length){
    uint64_t tail=0;
    for(size_t i=0;i<length;i++)tail|=((uint64_t)p[i])<<(8*i);
    h^=tail;h*=UINT64_C(1099511628211);
  }
  h^=h>>33;h*=UINT64_C(0xff51afd7ed558ccd);h^=h>>33;h*=UINT64_C(0xc4ceb9fe1a85ec53);h^=h>>33;
  return h;
}
static uint64_t swpl_string_hash_of(const char *s){return swpl_string_hash_of_len(s,strlen(s));}
/* An entry is stale when its id has since been re-registered with a
 * different value (swpl_set_string may reuse an id that the runtime
 * earlier auto-assigned). Such entries stay in the hash (open addressing
 * has no deletion) but must never be returned by the intern lookup. */
/* Fast path note: the by-id index usually holds the very same pointer
 * (owned strings and literals register their own buffer), so staleness
 * checks are pointer compares instead of fresh strcmp scans. */
static int swpl_intern_slot_is_current(int64_t id,const char *value){
  if(id>=0&&(uint64_t)id<string_by_id_cap&&string_by_id[id]){const char *cur=string_by_id[id];return cur==value||strcmp(cur,value)==0;}
  for(StringEntry *cur=strings;cur;cur=cur->next)if(cur->id==id)return cur->value==value||strcmp(cur->value,value)==0;
  return 0;
}
/* One probe serves both lookup and insert: ensures capacity, then
 * returns the slot holding a current duplicate, or the first empty
 * slot where the caller should insert. Inserts are almost always
 * misses, so a separate find+insert pair doubled the probe cost.
 * Slots are 16 bytes (value + hash32 + id32) so probes stay cache
 * local; load factor 0.7. Rehash reuses stored slot hashes. */
/* Content equality for a probe candidate. `length==SIZE_MAX` means
 * `s` is NUL-terminated (strcmp); otherwise `s` is a borrowed slice
 * that is NOT terminated at its end (JSON tokens, split pieces), so
 * equality is memcmp plus the slot's own terminator at `length`. */
static int swpl_intern_content_equal(const char *slot_value,const char *s,size_t length){
  if(slot_value==s)return 1;
  if(length==SIZE_MAX)return strcmp(slot_value,s)==0;
  return memcmp(slot_value,s,length)==0&&slot_value[length]=='\0';
}
static SwplInternSlot *swpl_intern_find_or_free_slot(const char *s,uint64_t h,size_t length){
  uint32_t h32=(uint32_t)(h>>32);
  if(!string_hash_cap||(string_hash_count+1)*10>=string_hash_cap*7){
    size_t ncap=string_hash_cap?string_hash_cap*2:1024;
    SwplInternSlot *next=(SwplInternSlot*)calloc(ncap,sizeof(*next));if(!next)return NULL;
    for(size_t i=0;i<string_hash_cap;i++){
      SwplInternSlot old=string_hash[i];if(!old.value)continue;
      size_t at=(size_t)old.hash&(ncap-1);
      while(next[at].value)at=(at+1)&(ncap-1);
      next[at]=old;
    }
    free(string_hash);string_hash=next;string_hash_cap=ncap;
  }
  size_t mask=string_hash_cap-1,at=(size_t)h32&mask;
  for(;;){
    SwplInternSlot *slot=&string_hash[at];
    if(!slot->value)return slot;
    if(slot->hash==h32){
      /* Current check inlined for the common case: index points at the
       * slot's own buffer. The helper keeps the stale-id fallback. */
      int32_t sid=slot->id;
      if(sid>=0&&(uint64_t)sid<string_by_id_cap&&string_by_id[sid]==slot->value){
        if(swpl_intern_content_equal(slot->value,s,length))return slot;
      }else if(swpl_intern_slot_is_current(sid,slot->value)&&swpl_intern_content_equal(slot->value,s,length))return slot;
    }
    at=(at+1)&mask;
  }
}
static void swpl_string_hash_insert(StringEntry *e){
  if(!e||!e->value)return;
  SwplInternSlot *slot=swpl_intern_find_or_free_slot(e->value,e->hash,SIZE_MAX);if(!slot||slot->value)return;
  slot->hash=(uint32_t)(e->hash>>32);slot->value=e->value;slot->id=(int32_t)e->id;string_hash_count++;
}
void swpl_set_string(int64_t id,const char *value){if(!value){swpl_exception_raise_named("ValueError","cannot register a null string");return;}if(id==INT64_MAX){swpl_exception_raise_named("OverflowError","string identifier space exhausted");return;}swpl_register_shutdown();StringEntry *e=swpl_string_entry_new();if(!e){swpl_exception_raise_named("MemoryError","unable to register string literal");return;}e->id=id;e->value=value;e->hash=swpl_string_hash_of(value);e->owns_value=0;e->next=strings;strings=e;swpl_string_index_set(id,value);swpl_string_cache_hash(id,value,e->hash);swpl_string_hash_insert(e);if(id>=next_string_id)next_string_id=id+1;}
void swpl_print_str_id(int64_t id){const char*value=swpl_string_lookup(id);if(value){puts(value);return;}swpl_exception_raise_named("RuntimeError","invalid string identifier during print");}
int64_t swpl_string_concat_id(int64_t a,int64_t b){const char*x=swpl_string_lookup(a),*y=swpl_string_lookup(b);if(!x||!y){swpl_exception_raise_named("RuntimeError","invalid string identifier in concatenation");return -1;}size_t nx=swpl_cached_bytelen(a,x),ny=swpl_cached_bytelen(b,y);if(ny>SIZE_MAX-nx-1||next_string_id==INT64_MAX){swpl_exception_raise_named("OverflowError","string allocation size or identifier overflow");return -1;}if(nx+ny+1<=8192){/* Stack temp: duplicates never touch the heap, misses copy once into the arena. */char buf[8192];memcpy(buf,x,nx);memcpy(buf+nx,y,ny);buf[nx+ny]='\0';return swpl_string_store_borrowed_len(buf,nx+ny);}char*z=(char*)malloc(nx+ny+1);if(!z){swpl_exception_raise_named("MemoryError","unable to concatenate strings");return -1;}memcpy(z,x,nx);memcpy(z+nx,y,ny);z[nx+ny]='\0';return swpl_string_store_owned_len(z,nx+ny);}
int64_t swpl_string_equal_id(int64_t a,int64_t b){const char*x=swpl_string_lookup(a),*y=swpl_string_lookup(b);if(!x||!y){swpl_exception_raise_named("RuntimeError","invalid string identifier in comparison");return 0;}if(a==b||x==y)return 1;if(swpl_cached_bytelen(a,x)!=swpl_cached_bytelen(b,y))return 0;return strcmp(x,y)==0?1:0;}
static int swpl_string_pair(int64_t text_id,int64_t fragment_id,const char**text,const char**fragment){*text=swpl_string_lookup(text_id);*fragment=swpl_string_lookup(fragment_id);if(!*text||!*fragment){swpl_exception_raise_named("ValueError","invalid string identifier in string operation");return 0;}return 1;}
int64_t swpl_str_contains_ids(int64_t text_id,int64_t fragment_id){const char*text,*fragment;if(!swpl_string_pair(text_id,fragment_id,&text,&fragment))return 0;return strstr(text,fragment)!=NULL;}
int64_t swpl_str_starts_with_ids(int64_t text_id,int64_t prefix_id){const char*text,*prefix;if(!swpl_string_pair(text_id,prefix_id,&text,&prefix))return 0;size_t n=strlen(prefix);return strncmp(text,prefix,n)==0;}
int64_t swpl_str_ends_with_ids(int64_t text_id,int64_t suffix_id){const char*text,*suffix;if(!swpl_string_pair(text_id,suffix_id,&text,&suffix))return 0;size_t nt=strlen(text),ns=strlen(suffix);return ns<=nt&&memcmp(text+nt-ns,suffix,ns)==0;}
int64_t swpl_str_find_bytes_ids(int64_t text_id,int64_t fragment_id){const char*text,*fragment;if(!swpl_string_pair(text_id,fragment_id,&text,&fragment))return -1;const char*found=strstr(text,fragment);return found?(int64_t)(found-text):-1;}
void swpl_assert(int64_t condition){if(!condition){swpl_exception_raise_named("AssertionError","assertion failed");}}
void swpl_exception_raise(int64_t type_id,int64_t message_id){
  if(swpl_current_exception_type>=0)return;
  swpl_current_exception_type=type_id;swpl_current_exception_message=message_id;
  if(swpl_exception_handler_top){
    /* Discard GC roots belonging to frames bypassed by the machine unwind.
     * The handler's caller frames remain linked and valid. */
    root_top=swpl_exception_handler_top->saved_roots;
    longjmp(swpl_exception_handler_top->target,1);
  }
}
int64_t swpl_exception_pending(void){return swpl_current_exception_type>=0?1:0;}
int64_t swpl_exception_type(void){return swpl_current_exception_type;}
int64_t swpl_exception_message(void){return swpl_current_exception_message;}
static const char *swpl_string_lookup(int64_t id);
int64_t swpl_exception_matches(int64_t type_id){
  if(swpl_current_exception_type<0)return 0;
  if(type_id<0)return 1;
  const char *actual=swpl_string_lookup(swpl_current_exception_type);
  const char *wanted=swpl_string_lookup(type_id);
  if(!actual||!wanted)return swpl_current_exception_type==type_id;
  if(strcmp(actual,wanted)==0)return 1;
  /* Built-in exception inheritance and aliases. */
  if(strcmp(wanted,"Exception")==0||strcmp(wanted,"BaseException")==0)return 1;
  if(strcmp(wanted,"RuntimeError")==0&&strcmp(actual,"AttributeError")==0)return 1;
  if(strcmp(wanted,"LookupError")==0&&(strcmp(actual,"IndexError")==0||strcmp(actual,"KeyError")==0))return 1;
  if(strcmp(wanted,"ArithmeticError")==0&&strcmp(actual,"ZeroDivisionError")==0)return 1;
  if((strcmp(wanted,"OSError")==0&&strcmp(actual,"IOError")==0)||(strcmp(wanted,"IOError")==0&&strcmp(actual,"OSError")==0))return 1;
  /* User-defined exception subclasses: walk the registered class
   * hierarchy so `except ValueError` also catches a custom
   * `class MyError(ValueError)` raised by name. */
  for(SwplRegisteredClass*r=registered_classes;r;r=r->next){
    if(strcmp(r->name,actual)!=0)continue;
    for(const SwplClass*k=&r->klass;k;k=k->base)if(k->name&&strcmp(k->name,wanted)==0)return 1;
    break;
  }
  return 0;
}
void swpl_exception_clear(void){swpl_current_exception_type=-1;swpl_current_exception_message=-1;}
void swpl_exception_restore_if_clear(int64_t type_id,int64_t message_id){
  if(swpl_current_exception_type<0&&type_id>=0){
    swpl_current_exception_type=type_id;
    swpl_current_exception_message=message_id;
  }
}

/* Run a generated SWPL thunk under a real C setjmp frame.  A raise in any
 * generated/native callee unwinds machine frames to this still-active frame.
 * Return 0 for normal completion, 1 when an exception was caught.  The
 * exception remains pending for the language-level handler to inspect. */
int swpl_exception_invoke(SwplThunk thunk,void *context,int64_t *result){
  if(!thunk||!result){swpl_exception_raise_named("RuntimeError","invalid exception trampoline arguments");return 1;}
  SwplExceptionHandler handler;
  handler.previous=swpl_exception_handler_top;
  handler.saved_roots=root_top;
  swpl_exception_handler_top=&handler;
  int jumped=setjmp(handler.target);
  if(jumped==0){
    *result=thunk(context);
    swpl_exception_handler_top=handler.previous;
    return 0;
  }
  /* raise() already restored root_top to saved_roots before longjmp. */
  root_top=handler.saved_roots;
  swpl_exception_handler_top=handler.previous;
  return 1;
}
char *swpl_input_line(void){
  size_t cap=128,len=0;
  char *s=(char*)malloc(cap);
  if(!s){swpl_exception_raise_named("MemoryError","unable to allocate input buffer");return NULL;}
  int c;
  while((c=getchar())!=EOF&&c!='\n'){
    if(len+1>=cap){
      if(cap>SIZE_MAX/2){free(s);swpl_exception_raise_named("OverflowError","input line exceeds addressable size");return NULL;}
      size_t next_cap=cap*2;
      char *next=(char*)realloc(s,next_cap);
      if(!next){free(s);swpl_exception_raise_named("MemoryError","unable to grow input buffer");return NULL;}
      s=next;cap=next_cap;
    }
    s[len++]=(char)c;
  }
  if(c==EOF&&ferror(stdin)){free(s);swpl_exception_raise_named("OSError","unable to read standard input");return NULL;}
  if(c==EOF&&len==0){free(s);swpl_exception_raise_named("EOFError","end of input");return NULL;}
  if(c=='\n'&&len>0&&s[len-1]=='\r')len--;
  s[len]='\0';
  return s;
}
int64_t swpl_len(const char *s){return s?(int64_t)strlen(s):0;}
void swpl_gc_push_frame(SwplRootFrame *f,void **slots,size_t count){f->slots=slots;f->count=count;f->previous=root_top;root_top=f;}
void swpl_gc_pop_frame(SwplRootFrame *f){if(root_top!=f){fputs("SWPL GC root-frame stack corruption\n",stderr);abort();}root_top=f->previous;}
/* Fibonacci hashing: one multiply plus a fold. Malloc addresses are
 * 16-byte aligned and near-sequential (fixed-stride allocations step
 * the raw product by a constant, often even, so its low mask bits
 * would only ever hit part of the table); folding the top bits down
 * restores full-width spread for the mask. */
static SWPL_ALWAYS_INLINE uint64_t swpl_ptrset_hash(const void *ptr){
  uint64_t h=(uint64_t)((uintptr_t)ptr>>4)*UINT64_C(0x9e3779b97f4a7c15);
  h^=h>>32;return h;
}
/* On 64-bit targets no user-space allocation (heap/mmap/text) lives below
 * 4 GiB, so small integers, string ids and byte values can never be a
 * registered pointer and skip the index probe entirely. */
static SWPL_ALWAYS_INLINE int swpl_ptr_plausible(const void *ptr){
  uintptr_t u=(uintptr_t)ptr;
  if(!u)return 0;
#if UINTPTR_MAX>UINT32_MAX
  if(u<UINT64_C(0x100000000))return 0;
#endif
  return 1;
}
/* Rebuild the table at exactly `cap` slots (power of two), dropping
 * tombstones left by removals. On allocation failure the old table is
 * kept and 0 is returned. */
static int swpl_ptrset_rehash(SwplPtrSet *set,size_t cap){
  if(cap<1024)cap=1024;
  if(cap>SIZE_MAX/sizeof(void*))return 0;
  const void **slots=(const void**)calloc(cap,sizeof(*slots));
  if(!slots)return 0;
  size_t mask=cap-1;
  for(size_t i=0;i<set->cap;i++){
    const void *ptr=set->slots[i];
    if(!ptr||ptr==(const void*)(uintptr_t)1)continue;
    size_t at=(size_t)(swpl_ptrset_hash(ptr)&(uint64_t)mask);
    while(slots[at])at=(at+1)&mask;
    slots[at]=ptr;
  }
  free((void*)set->slots);
  set->slots=slots;set->cap=cap;set->used=set->len;
  return 1;
}
/* Smallest power-of-two capacity holding `len` live entries at <=50% load. */
static size_t swpl_ptrset_fit_cap(size_t len){
  size_t want=len+1;
  want=want>SIZE_MAX/2?SIZE_MAX:want*2;
  size_t cap=1024;
  while(cap<want){if(cap>SIZE_MAX/2){cap=want;break;}cap*=2;}
  return cap;
}
static SWPL_ALWAYS_INLINE int swpl_ptrset_contains(const SwplPtrSet *set,const void *ptr){
  if(!ptr||!set->cap)return 0;
  size_t mask=set->cap-1;
  size_t at=(size_t)(swpl_ptrset_hash(ptr)&(uint64_t)mask);
  for(;;){
    const void *slot=set->slots[at];
    if(slot==ptr)return 1;
    if(!slot)return 0;
    at=(at+1)&mask;
  }
}
static void swpl_ptrset_insert(SwplPtrSet *set,const void *ptr){
  if(!ptr)return;
  if(!set->complete)return;
  if(!set->cap||(set->used+1)*10>=set->cap*7){
    /* Tombstones from removals inflate `used` without bound across
     * allocation epochs. If the live set still fits at <=50% load,
     * rehash at the same capacity to drop tombstones instead of
     * doubling the table for entries that no longer exist; grow only
     * when the live set itself needs the room. */
    size_t cap=swpl_ptrset_fit_cap(set->len);
    if(set->cap&&cap<set->cap)cap=set->cap;
    if(!swpl_ptrset_rehash(set,cap)){set->complete=0;return;}
  }
  size_t mask=set->cap-1;
  size_t at=(size_t)(swpl_ptrset_hash(ptr)&(uint64_t)mask);
  size_t tombstone=SIZE_MAX;
  for(;;){
    const void *slot=set->slots[at];
    if(slot==ptr)return;
    if(!slot){
      size_t target=tombstone!=SIZE_MAX?tombstone:at;
      set->slots[target]=ptr;set->len++;
      if(tombstone==SIZE_MAX)set->used++;
      return;
    }
    if(slot==(const void*)(uintptr_t)1&&tombstone==SIZE_MAX)tombstone=at;
    at=(at+1)&mask;
  }
}
static void swpl_ptrset_remove(SwplPtrSet *set,const void *ptr){
  if(!ptr||!set->cap||!set->complete)return;
  size_t mask=set->cap-1;
  size_t at=(size_t)(swpl_ptrset_hash(ptr)&(uint64_t)mask);
  for(;;){
    const void *slot=set->slots[at];
    if(slot==ptr){set->slots[at]=(const void*)(uintptr_t)1;if(set->len)set->len--;return;}
    if(!slot)return;
    at=(at+1)&mask;
  }
}
SwplObject *swpl_object_alloc(const SwplClass *klass){if(!klass){swpl_exception_raise_named("TypeError","cannot allocate an object without class metadata");return NULL;}if(klass->instance_size>SIZE_MAX-sizeof(SwplObject)||allocated_bytes>SIZE_MAX-(sizeof(SwplObject)+klass->instance_size)||live_count==SIZE_MAX){swpl_exception_raise_named("OverflowError","object allocation size or live-object count overflow");return NULL;}/* Collect before allocating: the new object is not yet published, while all previously live native references must already be present in generated root frames. */if(allocated_bytes>=next_gc)swpl_gc_collect();SwplObject*o=(SwplObject*)calloc(1,sizeof(*o)+klass->instance_size);if(!o){swpl_exception_raise_named("MemoryError","unable to allocate native object");return NULL;}o->klass=klass;o->ref_count=1;o->next=heap_head;heap_head=o;swpl_ptrset_insert(&swpl_object_index,o);live_count++;allocated_bytes+=sizeof(*o)+klass->instance_size;return o;}
static const SwplClass *swpl_class_find(uint32_t type_id){for(SwplRegisteredClass*r=registered_classes;r;r=r->next)if(r->klass.type_id==type_id)return &r->klass;return NULL;}
const SwplClass *swpl_class_register(uint32_t type_id,const char *name,uint32_t base_type_id,size_t instance_size,const size_t *pointer_offsets,size_t pointer_count,const char *const *method_names,const SwplMethod *methods,size_t method_count){
  if(!type_id||!name||(!pointer_offsets&&pointer_count)||(!method_names&&method_count)||(!methods&&method_count))return NULL;
  const SwplClass *base=base_type_id?swpl_class_find(base_type_id):NULL;
  if(base_type_id&&!base)return NULL;
  if(base&&instance_size<base->instance_size)return NULL;
  for(size_t i=0;i<pointer_count;i++){if(pointer_offsets[i]>instance_size||sizeof(void*)>instance_size-pointer_offsets[i])return NULL;if(pointer_offsets[i]%_Alignof(void*)!=0)return NULL;}
  if(swpl_class_find(type_id))return NULL;
  for(SwplRegisteredClass*r=registered_classes;r;r=r->next)if(strcmp(r->name,name)==0)return NULL;
  SwplRegisteredClass*r=(SwplRegisteredClass*)calloc(1,sizeof(*r));if(!r)return NULL;
  r->name=(char*)malloc(strlen(name)+1);if(!r->name){free(r);return NULL;}strcpy(r->name,name);
  size_t inherited_pointer_count=base&&base->gc?base->gc->field_count:0;
  if(pointer_count>SIZE_MAX-inherited_pointer_count)goto fail;
  size_t total_pointer_count=inherited_pointer_count+pointer_count;
  if(total_pointer_count){
    if(total_pointer_count>SIZE_MAX/sizeof(size_t))goto fail;
    r->pointer_offsets=(size_t*)malloc(total_pointer_count*sizeof(size_t));if(!r->pointer_offsets)goto fail;
    size_t copied=0;
    if(inherited_pointer_count){memcpy(r->pointer_offsets,base->gc->pointer_offsets,inherited_pointer_count*sizeof(size_t));copied=inherited_pointer_count;}
    for(size_t i=0;i<pointer_count;i++){
      int duplicate=0;for(size_t j=0;j<copied;j++)if(r->pointer_offsets[j]==pointer_offsets[i]){duplicate=1;break;}
      if(!duplicate)r->pointer_offsets[copied++]=pointer_offsets[i];
    }
    total_pointer_count=copied;
  }
  if(method_count){r->method_names=(char**)calloc(method_count,sizeof(char*));r->methods=(SwplMethod*)malloc(method_count*sizeof(SwplMethod));if(!r->method_names||!r->methods)goto fail;for(size_t i=0;i<method_count;i++){if(!method_names[i]||!methods[i])goto fail;r->method_names[i]=(char*)malloc(strlen(method_names[i])+1);if(!r->method_names[i])goto fail;strcpy(r->method_names[i],method_names[i]);r->methods[i]=methods[i];}}
  r->descriptor.field_count=total_pointer_count;r->descriptor.pointer_offsets=r->pointer_offsets;
  r->vtable.method_count=method_count;r->vtable.method_names=(const char *const*)r->method_names;r->vtable.methods=r->methods;
  r->klass.type_id=type_id;r->klass.name=r->name;r->klass.instance_size=instance_size;r->klass.gc=&r->descriptor;r->klass.vtable=&r->vtable;r->klass.base=base;
  r->next=registered_classes;registered_classes=r;return &r->klass;
fail:
  if(r->method_names)for(size_t i=0;i<method_count;i++)free(r->method_names[i]);
  free(r->method_names);free(r->methods);free(r->pointer_offsets);free(r->name);free(r);return NULL;
}
SwplObject *swpl_object_new(uint32_t type_id){return swpl_object_alloc(swpl_class_find(type_id));}
SwplObject *swpl_object_new_by_name_id(int64_t class_name_id){
  const char *name=swpl_string_lookup(class_name_id);
  if(!name){swpl_exception_raise_named("NameError","invalid class-name string id");return NULL;}
  for(SwplRegisteredClass*r=registered_classes;r;r=r->next)if(strcmp(r->name,name)==0)return swpl_object_alloc(&r->klass);
  swpl_exception_raise_named("TypeError","unknown native class");return NULL;
}
int64_t swpl_object_is_instance_of_name_id(SwplObject*object,int64_t class_name_id){
  const char *name=swpl_string_lookup(class_name_id);if(!object||!name)return 0;
  for(const SwplClass*k=object->klass;k;k=k->base)if(k->name&&strcmp(k->name,name)==0)return 1;
  return 0;
}
SwplObject *swpl_object_retain(SwplObject *o){if(o){if(o->ref_count==SIZE_MAX){swpl_exception_raise_named("OverflowError","object reference count overflow");return NULL;}o->ref_count++;}return o;}
size_t swpl_object_ref_count(const SwplObject *o){return o?o->ref_count:0;}
static int swpl_is_pointer_field(const SwplClass *k,size_t off){for(;k;k=k->base){if(k->gc)for(size_t i=0;i<k->gc->field_count;i++)if(k->gc->pointer_offsets[i]==off)return 1;}return 0;}
void swpl_object_release(SwplObject *o){
  if(!o)return;
  if(o->ref_count==0){swpl_exception_raise_named("RuntimeError","object reference count underflow");return;}
  if(--o->ref_count!=0)return;
  /* Detach before recursively releasing children so self-referential fields cannot
     double-free this object. Cycles with multiple owners are reclaimed by the
     explicit cycle collector, never by an allocation-triggered tracing pause. */
  SwplObject **link=&heap_head;while(*link&&*link!=o)link=&(*link)->next;
  if(*link==o)*link=o->next;
  if(live_count)live_count--;
  if(allocated_bytes>=sizeof(*o)+o->klass->instance_size)allocated_bytes-=sizeof(*o)+o->klass->instance_size;
  const SwplClass *k=o->klass;
  if(k&&k->gc)for(size_t i=0;i<k->gc->field_count;i++){size_t off=k->gc->pointer_offsets[i];if(off<=k->instance_size&&sizeof(void*)<=k->instance_size-off){void *value=NULL;memcpy(&value,o->payload+off,sizeof(value));SwplObject *child=swpl_find_heap_object(value);if(child)swpl_object_release(child);}}
  swpl_ptrset_remove(&swpl_object_index,o);
  free(o);
}
void *swpl_object_payload(SwplObject *o){return o?o->payload:NULL;}
const SwplClass *swpl_object_class(SwplObject *o){return o?o->klass:NULL;}
int64_t swpl_object_is_a(SwplObject *o,const SwplClass *klass){if(!o||!klass)return 0;for(const SwplClass*k=o->klass;k;k=k->base)if(k==klass)return 1;return 0;}
int64_t swpl_object_field_get(SwplObject*o,size_t off){int64_t v=0;if(!o||off>o->klass->instance_size||sizeof(v)>o->klass->instance_size-off){swpl_exception_raise_named("AttributeError","invalid object field read");return 0;}memcpy(&v,o->payload+off,sizeof(v));return v;}
void swpl_object_field_set(SwplObject*o,size_t off,int64_t v){
  if(!o||off>o->klass->instance_size||sizeof(v)>o->klass->instance_size-off){swpl_exception_raise_named("AttributeError","invalid object field write");return;}
  if(swpl_is_pointer_field(o->klass,off)){
    void *old_value=NULL;memcpy(&old_value,o->payload+off,sizeof(old_value));void *next_value=(void*)(uintptr_t)(uint64_t)v;
    if(old_value==next_value)return;
    SwplObject *next_object=swpl_find_heap_object(next_value);SwplObject *old_object=swpl_find_heap_object(old_value);
    int next_is_container=swpl_find_native_list(next_value)!=NULL||swpl_find_native_map(next_value)!=NULL;
    /* Dynamic `any` fields may contain scalar payloads. Unknown values are
     * stored as-is and ignored by tracing; known managed objects are retained. */
    if(next_object&&!swpl_object_retain(next_object))return;
    (void)next_is_container;
    memcpy(o->payload+off,&next_value,sizeof(next_value));if(old_object)swpl_object_release(old_object);return;
  }
  memcpy(o->payload+off,&v,sizeof(v));
}
static SwplObject *swpl_find_heap_object(const void *candidate){
  if(!swpl_ptr_plausible(candidate))return NULL;
  if(swpl_object_index.complete)
    return swpl_ptrset_contains(&swpl_object_index,candidate)?(SwplObject*)candidate:NULL;
  for(SwplObject*o=heap_head;o;o=o->next)if((const void*)o==candidate)return o;
  return NULL;
}
/* Native lists/maps live in bump-allocated blocks, like any-values:
 * creation used to pay a calloc plus a pointer-set insert, and every
 * validation a hash probe. Validation is now block-range + stride +
 * magic stamp (cleared by the sweep for dead containers); wild
 * pointers fail the range check without being dereferenced. The GC
 * sweep frees each container's items/entries array, drops its live
 * count, and reclaims blocks that reach zero live. */
#define SWPL_ARENA_BLOCKS(TYPE,LOW,BLOCK,PER_BLOCK) \
typedef struct Swpl##BLOCK##Block { struct Swpl##BLOCK##Block *next; size_t used,live; TYPE values[PER_BLOCK]; } Swpl##BLOCK##Block; \
static Swpl##BLOCK##Block *swpl_##LOW##_blocks,*swpl_##LOW##_block_cur; \
static TYPE *swpl_##LOW##_alloc(void){ \
  Swpl##BLOCK##Block *b=swpl_##LOW##_block_cur; \
  if(!b||b->used>=PER_BLOCK){ b=(Swpl##BLOCK##Block*)calloc(1,sizeof(*b)); if(!b)return NULL; b->next=swpl_##LOW##_blocks; swpl_##LOW##_blocks=b; swpl_##LOW##_block_cur=b; } \
  TYPE *v=&b->values[b->used++]; b->live++; return v; } \
static Swpl##BLOCK##Block *swpl_##LOW##_block_of(const void *ptr){ \
  uintptr_t u=(uintptr_t)ptr; \
  for(Swpl##BLOCK##Block *b=swpl_##LOW##_blocks;b;b=b->next){ uintptr_t lo=(uintptr_t)b->values,hi=lo+sizeof(b->values); if(u>=lo&&u<hi)return b; } \
  return NULL; } \
static TYPE *swpl_##LOW##_from_block(const void *ptr){ \
  Swpl##BLOCK##Block *b=swpl_##LOW##_block_of(ptr); if(!b)return NULL; \
  if(((uintptr_t)ptr-(uintptr_t)b->values)%sizeof(TYPE))return NULL; \
  return (TYPE*)ptr; } \
static void swpl_##LOW##_release(TYPE *v){ Swpl##BLOCK##Block *b=swpl_##LOW##_block_of(v); if(b&&b->live)b->live--; } \
static void swpl_##LOW##_reclaim(void){ \
  Swpl##BLOCK##Block **bp=&swpl_##LOW##_blocks; \
  while(*bp){ Swpl##BLOCK##Block *b=*bp; if(b->live){bp=&b->next;continue;} *bp=b->next; if(swpl_##LOW##_block_cur==b)swpl_##LOW##_block_cur=NULL; free(b); } } \
static void swpl_##LOW##_free_all(void){ while(swpl_##LOW##_blocks){Swpl##BLOCK##Block *n=swpl_##LOW##_blocks->next;free(swpl_##LOW##_blocks);swpl_##LOW##_blocks=n;} swpl_##LOW##_block_cur=NULL; }
#define SWPL_LIST_MAGIC UINT64_C(0x5357504c4c495354) /* "SWPLLIST" */
#define SWPL_MAP_MAGIC UINT64_C(0x5357504c4d415031)  /* "SWPLMAP1" */
SWPL_ARENA_BLOCKS(SwplNativeList,list,NativeList,4096)
SWPL_ARENA_BLOCKS(SwplNativeMap,map,NativeMap,4096)
static SwplNativeList *swpl_find_native_list(const void *candidate){
  if(!swpl_ptr_plausible(candidate))return NULL;
  SwplNativeList *l=swpl_list_from_block(candidate);
  return l&&l->magic==SWPL_LIST_MAGIC?l:NULL;
}
static SwplNativeMap *swpl_find_native_map(const void *candidate){
  if(!swpl_ptr_plausible(candidate))return NULL;
  SwplNativeMap *m=swpl_map_from_block(candidate);
  return m&&m->magic==SWPL_MAP_MAGIC?m:NULL;
}
/* Any-values live in bump-allocated blocks. Boxing/unboxing used to
 * pay a malloc plus a hash-table insert/probe per value (the pointer
 * set index). Validation is instead: pointer inside a known block at
 * struct stride, plus a magic stamp the GC sweep clears for dead
 * values -- wild integer pointers fail the range check and are never
 * dereferenced. Blocks whose live count reaches zero are freed by the
 * sweep, so churn does not grow memory without bound. */
#define SWPL_ANY_MAGIC UINT64_C(0x5357504c414e5931) /* "SWPLANY1" */
#define SWPL_ANY_BLOCK_VALUES 16384
typedef struct SwplAnyBlock {
  struct SwplAnyBlock *next;
  size_t used; /* slots handed out (bump frontier) */
  size_t live; /* currently live values in this block */
  SwplAnyValue values[SWPL_ANY_BLOCK_VALUES];
} SwplAnyBlock;
static SwplAnyBlock *swpl_any_blocks;    /* all blocks, newest first */
static SwplAnyBlock *swpl_any_block_cur; /* allocation frontier block */
static SwplAnyValue *swpl_any_alloc(void){
  SwplAnyBlock *b=swpl_any_block_cur;
  if(!b||b->used>=SWPL_ANY_BLOCK_VALUES){
    b=(SwplAnyBlock*)calloc(1,sizeof(*b));
    if(!b)return NULL;
    b->next=swpl_any_blocks;swpl_any_blocks=b;swpl_any_block_cur=b;
  }
  SwplAnyValue *v=&b->values[b->used++];
  b->live++;
  return v;
}
static SwplAnyBlock *swpl_any_block_of(const void *ptr){
  uintptr_t u=(uintptr_t)ptr;
  for(SwplAnyBlock *b=swpl_any_blocks;b;b=b->next){
    uintptr_t lo=(uintptr_t)b->values,hi=lo+sizeof(b->values);
    if(u>=lo&&u<hi)return b;
  }
  return NULL;
}
enum { SWPL_ANY_INT=1,SWPL_ANY_FLOAT,SWPL_ANY_BOOL,SWPL_ANY_STR,SWPL_ANY_NONE,SWPL_ANY_OBJECT,SWPL_ANY_LIST,SWPL_ANY_MAP,SWPL_ANY_FUNCTION };
static SwplAnyValue *swpl_find_any_value(const void *candidate){
  if(!swpl_ptr_plausible(candidate))return NULL;
  SwplAnyBlock *b=swpl_any_block_of(candidate);
  if(!b)return NULL;
  if(((uintptr_t)candidate-(uintptr_t)b->values)%sizeof(SwplAnyValue))return NULL;
  SwplAnyValue *v=(SwplAnyValue*)candidate;
  if(v->magic!=SWPL_ANY_MAGIC)return NULL;
  if(v->tag<SWPL_ANY_INT||v->tag>SWPL_ANY_FUNCTION)return NULL;
  return v;
}
int64_t swpl_any_box(int64_t tag,int64_t payload){
  if(tag<SWPL_ANY_INT||tag>SWPL_ANY_FUNCTION||(tag==SWPL_ANY_STR&&!swpl_string_lookup(payload))||
     (tag==SWPL_ANY_OBJECT&&!swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)payload))||
     (tag==SWPL_ANY_LIST&&!swpl_find_native_list((const void*)(uintptr_t)(uint64_t)payload))||
     (tag==SWPL_ANY_MAP&&!swpl_find_native_map((const void*)(uintptr_t)(uint64_t)payload))){
    swpl_exception_raise_named("TypeError","cannot box an invalid dynamic value");return 0;
  }
  SwplAnyValue*v=swpl_any_alloc();
  if(!v){swpl_exception_raise_named("MemoryError","unable to allocate dynamic value");return 0;}
  v->tag=tag;v->payload=payload;v->magic=SWPL_ANY_MAGIC;v->marked=0;v->next=swpl_any_values;swpl_any_values=v;
  return (int64_t)(uintptr_t)v;
}
/* Parser-internal box: the payload was just constructed by the runtime
 * (fresh list/map, just-interned string), so the payload validation
 * probes of swpl_any_box (pointer-set lookups) are skipped. */
static int64_t swpl_any_box_trusted(int64_t tag,int64_t payload){
  SwplAnyValue*v=swpl_any_alloc();
  if(!v){swpl_exception_raise_named("MemoryError","unable to allocate dynamic value");return 0;}
  v->tag=tag;v->payload=payload;v->magic=SWPL_ANY_MAGIC;v->marked=0;v->next=swpl_any_values;swpl_any_values=v;
  return (int64_t)(uintptr_t)v;
}
static SwplAnyValue *swpl_require_any(int64_t value){
  SwplAnyValue*v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  if(!v)swpl_exception_raise_named("TypeError","expected a tagged dynamic value");
  return v;
}
int64_t swpl_any_tag(int64_t value){SwplAnyValue*v=swpl_require_any(value);return v?v->tag:0;}
int64_t swpl_any_unbox(int64_t value,int64_t expected_tag){
  SwplAnyValue*v=swpl_require_any(value);if(!v)return 0;
  if(v->tag==SWPL_ANY_NONE)return 0;
  if(v->tag==expected_tag)return v->payload;
  if(expected_tag==SWPL_ANY_FLOAT&&v->tag==SWPL_ANY_INT){double converted=(double)v->payload;int64_t bits;memcpy(&bits,&converted,sizeof(bits));return bits;}
  if(expected_tag==SWPL_ANY_INT&&v->tag==SWPL_ANY_BOOL)return v->payload;
  swpl_exception_raise_named("TypeError","dynamic value has an incompatible type");return 0;
}
int64_t swpl_any_truth(int64_t value){
  SwplAnyValue*v=swpl_require_any(value);if(!v)return 0;
  switch(v->tag){
    case SWPL_ANY_INT:case SWPL_ANY_BOOL:return v->payload!=0;
    case SWPL_ANY_FLOAT:{double n;memcpy(&n,&v->payload,sizeof(n));return n!=0.0;}
    case SWPL_ANY_STR:{const char*s=swpl_string_lookup(v->payload);return s&&*s;}
    case SWPL_ANY_NONE:return 0;
    case SWPL_ANY_OBJECT:return v->payload!=0;
    case SWPL_ANY_LIST:{SwplNativeList*l=swpl_find_native_list((const void*)(uintptr_t)(uint64_t)v->payload);return l&&l->len!=0;}
    case SWPL_ANY_MAP:{SwplNativeMap*m=swpl_find_native_map((const void*)(uintptr_t)(uint64_t)v->payload);return m&&m->len!=0;}
    default:swpl_exception_raise_named("TypeError","invalid dynamic value tag");return 0;
  }
}
static int swpl_any_number(SwplAnyValue*v,double*number,int64_t*integer,int*floating){
  if(v->tag==SWPL_ANY_INT||v->tag==SWPL_ANY_BOOL){*integer=v->payload;*number=(double)v->payload;*floating=0;return 1;}
  if(v->tag==SWPL_ANY_FLOAT){memcpy(number,&v->payload,sizeof(*number));*integer=0;*floating=1;return 1;}
  return 0;
}
int64_t swpl_any_unary(int64_t value,int64_t op){
  SwplAnyValue*v=swpl_require_any(value);if(!v)return 0;
  if(op==4)return !swpl_any_truth(value);
  if(v->tag==SWPL_ANY_FLOAT){
    double n;memcpy(&n,&v->payload,sizeof(n));
    if(op==1)n=-n;else if(op!=2){swpl_exception_raise_named("TypeError","unsupported unary operator for dynamic float");return 0;}
    int64_t bits;memcpy(&bits,&n,sizeof(bits));return swpl_any_box(SWPL_ANY_FLOAT,bits);
  }
  if(v->tag==SWPL_ANY_INT||v->tag==SWPL_ANY_BOOL){
    int64_t n=v->payload;
    if(op==1){if(n==INT64_MIN){swpl_exception_raise_named("OverflowError","dynamic integer negation overflow");return 0;}n=-n;}
    else if(op==3)n=~n;else if(op!=2){swpl_exception_raise_named("TypeError","unsupported unary operator for dynamic integer");return 0;}
    return swpl_any_box(SWPL_ANY_INT,n);
  }
  swpl_exception_raise_named("TypeError","unsupported unary operator for dynamic value");return 0;
}
int64_t swpl_percent_format_any(int64_t fmt_id,int64_t value);
int64_t swpl_percent_format_list(int64_t fmt_id,void *container,int64_t mode);
int64_t swpl_any_binary(int64_t left,int64_t right,int64_t op){
  SwplAnyValue*a=swpl_require_any(left),*b=swpl_require_any(right);if(!a||!b)return 0;
  if(op==8||op==9){
    int equal=0;
    if((a->tag==SWPL_ANY_INT||a->tag==SWPL_ANY_BOOL)&&(b->tag==SWPL_ANY_INT||b->tag==SWPL_ANY_BOOL))equal=a->payload==b->payload;
    else if(a->tag==SWPL_ANY_FLOAT&&b->tag==SWPL_ANY_FLOAT){double x,y;memcpy(&x,&a->payload,8);memcpy(&y,&b->payload,8);equal=x==y;}
    else if(a->tag==SWPL_ANY_STR&&b->tag==SWPL_ANY_STR){const char*x=swpl_string_lookup(a->payload),*y=swpl_string_lookup(b->payload);equal=x&&y&&strcmp(x,y)==0;}
    else if(a->tag==SWPL_ANY_NONE&&b->tag==SWPL_ANY_NONE)equal=1;
    else if(a->tag==b->tag&&(a->tag==SWPL_ANY_OBJECT||a->tag==SWPL_ANY_LIST||a->tag==SWPL_ANY_MAP))equal=a->payload==b->payload;
    else if((a->tag==SWPL_ANY_INT||a->tag==SWPL_ANY_BOOL||a->tag==SWPL_ANY_FLOAT)&&(b->tag==SWPL_ANY_INT||b->tag==SWPL_ANY_BOOL||b->tag==SWPL_ANY_FLOAT)){double x,y;int64_t ix,iy;int fx,fy;swpl_any_number(a,&x,&ix,&fx);swpl_any_number(b,&y,&iy,&fy);equal=x==y;}
    return op==8?equal:!equal;
  }
  if(a->tag==SWPL_ANY_STR&&b->tag==SWPL_ANY_STR&&op==1){
    int64_t joined=swpl_string_concat_id(a->payload,b->payload);return swpl_exception_pending()?0:swpl_any_box(SWPL_ANY_STR,joined);
  }
  if(a->tag==SWPL_ANY_STR&&b->tag==SWPL_ANY_STR&&op>=10&&op<=13){
    const char*x=swpl_string_lookup(a->payload),*y=swpl_string_lookup(b->payload);int c=strcmp(x,y);
    return op==10?c<0:op==11?c<=0:op==12?c>0:c>=0;
  }
  if(op==6&&a->tag==SWPL_ANY_STR){
    /* Python %-formatting with a dynamic format string: `fmt % args`
     * where the format arrived through `any`. Lists act as the
     * argument tuple and maps as mapping arguments, mirroring the
     * statically typed paths in codegen. */
    int64_t formatted;
    if(b->tag==SWPL_ANY_LIST)formatted=swpl_percent_format_list(a->payload,(void*)(uintptr_t)(uint64_t)b->payload,0);
    else if(b->tag==SWPL_ANY_MAP)formatted=swpl_percent_format_list(a->payload,(void*)(uintptr_t)(uint64_t)b->payload,5);
    else formatted=swpl_percent_format_any(a->payload,right);
    if(formatted<0||swpl_exception_pending())return 0;
    return swpl_any_box(SWPL_ANY_STR,formatted);
  }
  double x,y;int64_t ix,iy;int fx,fy;
  if(!swpl_any_number(a,&x,&ix,&fx)||!swpl_any_number(b,&y,&iy,&fy)){
    swpl_exception_raise_named("TypeError","unsupported operands for dynamic binary operator");return 0;
  }
  if(op>=10&&op<=13)return op==10?x<y:op==11?x<=y:op==12?x>y:x>=y;
  if(op==4||fx||fy){
    double result;
    if(op==1)result=x+y;else if(op==2)result=x-y;else if(op==3)result=x*y;
    else if(op==4){if(y==0.0){swpl_exception_raise_named("ZeroDivisionError","division by zero");return 0;}result=x/y;}
    else if(op==5){if(y==0.0){swpl_exception_raise_named("ZeroDivisionError","division by zero");return 0;}result=floor(x/y);}
    else if(op==6){if(y==0.0){swpl_exception_raise_named("ZeroDivisionError","modulo by zero");return 0;}result=fmod(x,y);if(result!=0.0&&((result<0.0)!=(y<0.0)))result+=y;}
    else if(op==7)result=pow(x,y);
    else{swpl_exception_raise_named("TypeError","unsupported dynamic numeric operator");return 0;}
    int64_t bits;memcpy(&bits,&result,sizeof(bits));return swpl_any_box(SWPL_ANY_FLOAT,bits);
  }
  int64_t result=0;
  if(op==1){if(__builtin_add_overflow(ix,iy,&result))goto overflow;}
  else if(op==2){if(__builtin_sub_overflow(ix,iy,&result))goto overflow;}
  else if(op==3){if(__builtin_mul_overflow(ix,iy,&result))goto overflow;}
  else if(op==5){return swpl_any_box(SWPL_ANY_INT,swpl_floor_div_i64(ix,iy));}
  else if(op==6){return swpl_any_box(SWPL_ANY_INT,swpl_floor_mod_i64(ix,iy));}
  else if(op==7){return swpl_any_box(SWPL_ANY_INT,swpl_pow_i64(ix,iy));}
  else if(op==14||op==15||op==16){int64_t r=op==14?(ix&iy):op==15?(ix|iy):(ix^iy);return swpl_any_box(SWPL_ANY_INT,r);}
  else if(op==17||op==18){
    if(iy<0){swpl_exception_raise_named("ValueError","negative shift count");return 0;}
    if(iy>=64){return swpl_any_box(SWPL_ANY_INT,op==17?0:(ix<0?-1:0));}
    return swpl_any_box(SWPL_ANY_INT,op==17?(ix<<(unsigned)iy):(ix>>(unsigned)iy));
  }
  else{swpl_exception_raise_named("TypeError","unsupported dynamic integer operator");return 0;}
  if(swpl_exception_pending())return 0;
  return swpl_any_box(SWPL_ANY_INT,result);
overflow:
  swpl_exception_raise_named("OverflowError","dynamic integer arithmetic overflow");return 0;
}
static int swpl_trace_candidate(const void *candidate,SwplObject **work,size_t capacity,size_t *used,unsigned depth){
  if(!candidate)return 1;
  /* Containers are external native allocations. Their pointer identity is
   * checked against registries before interpreting any root as an object. */
  if(depth>256)return 0;
  SwplAnyValue*v=swpl_find_any_value(candidate);
  if(v){if(v->marked)return 1;v->marked=1;if(v->tag==SWPL_ANY_OBJECT||v->tag==SWPL_ANY_LIST||v->tag==SWPL_ANY_MAP)return swpl_trace_candidate((const void*)(uintptr_t)(uint64_t)v->payload,work,capacity,used,depth+1);return 1;}
  SwplNativeList*l=swpl_find_native_list(candidate);
  if(l){if(l->marked)return 1;l->marked=1;for(size_t i=0;i<l->len;i++)if(!swpl_trace_candidate((const void*)(uintptr_t)(uint64_t)l->items[i],work,capacity,used,depth+1))return 0;return 1;}
  SwplNativeMap*m=swpl_find_native_map(candidate);
  if(m){if(m->marked)return 1;m->marked=1;for(size_t i=0;i<m->cap;i++)if(m->entries[i].used){if(!swpl_trace_candidate((const void*)(uintptr_t)(uint64_t)m->entries[i].value,work,capacity,used,depth+1))return 0;}return 1;}
  SwplObject*o=swpl_find_heap_object(candidate);
  if(!o||o->marked)return 1;
  o->marked=1;if(*used>=capacity)return 0;work[(*used)++]=o;return 1;
}
static void swpl_clear_container_marks(void){for(SwplNativeList*l=swpl_lists;l;l=l->next)l->marked=0;for(SwplNativeMap*m=swpl_maps;m;m=m->next)m->marked=0;}
static void swpl_clear_any_marks(void){for(SwplAnyValue*v=swpl_any_values;v;v=v->next)v->marked=0;}
static void swpl_clear_object_marks(void){for(SwplObject*o=heap_head;o;o=o->next)o->marked=0;}
static int swpl_trace_coroutine_roots(SwplObject **work,size_t capacity,size_t *used);
static int trace_marked_objects(void){
  /* Worklist tracing is iterative for managed objects (no C-stack growth).
   * Native collection nesting is bounded; exceeding the bound defers a cycle. */
  if(live_count>SIZE_MAX/sizeof(SwplObject*))return 0;
  size_t capacity=live_count?live_count:1;
  SwplObject **work=(SwplObject**)malloc(capacity*sizeof(SwplObject*));
  if(!work)return 0;
  size_t used=0;swpl_clear_container_marks();swpl_clear_any_marks();
  for(size_t i=0;i<global_count;i++)if(global_initialized[i]&&!swpl_trace_candidate((const void*)(uintptr_t)(uint64_t)global_values[i],work,capacity,&used,0)){swpl_clear_container_marks();swpl_clear_any_marks();swpl_clear_object_marks();free(work);return 0;}
  for(SwplRootFrame*f=root_top;f;f=f->previous){
    for(size_t i=0;i<f->count;i++)if(!swpl_trace_candidate(f->slots[i],work,capacity,&used,0)){swpl_clear_container_marks();swpl_clear_any_marks();swpl_clear_object_marks();free(work);return 0;}
  }
  if(!swpl_trace_coroutine_roots(work,capacity,&used)){swpl_clear_container_marks();swpl_clear_any_marks();swpl_clear_object_marks();free(work);return 0;}
  while(used){
    SwplObject*o=work[--used];
    if(!o->klass||!o->klass->gc)continue;
    const SwplGcDescriptor*d=o->klass->gc;
    for(size_t i=0;i<d->field_count;i++){
      size_t off=d->pointer_offsets[i];
      if(off<=o->klass->instance_size&&sizeof(void*)<=o->klass->instance_size-off){
        SwplObject*child=NULL;memcpy(&child,o->payload+off,sizeof(child));
        if(child&&!swpl_trace_candidate(child,work,capacity,&used,0)){swpl_clear_container_marks();swpl_clear_any_marks();swpl_clear_object_marks();free(work);return 0;}
      }
    }
  }
  free(work);return 1;
}
static void swpl_sweep_native_containers(void){
  SwplNativeList **list_link=&swpl_lists;
  while(*list_link){SwplNativeList*l=*list_link;if(l->marked){l->marked=0;list_link=&l->next;continue;}
    for(size_t i=0;i<l->len;i++){SwplObject*child=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)l->items[i]);if(child&&child->marked&&child->ref_count)child->ref_count--;}
    *list_link=l->next;l->magic=0;swpl_list_release(l);free(l->items);
  }
  SwplNativeMap **map_link=&swpl_maps;
  while(*map_link){SwplNativeMap*m=*map_link;if(m->marked){m->marked=0;map_link=&m->next;continue;}
    for(size_t i=0;i<m->cap;i++)if(m->entries[i].used){SwplObject*child=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)m->entries[i].value);if(child&&child->marked&&child->ref_count)child->ref_count--;}
    *map_link=m->next;m->magic=0;swpl_map_release(m);free(m->entries);
  }
  swpl_list_reclaim();
  swpl_map_reclaim();
}
void swpl_gc_collect(void){
  if(!trace_marked_objects())return;
  swpl_sweep_native_containers();
  SwplAnyValue **any_link=&swpl_any_values;
  while(*any_link){SwplAnyValue*v=*any_link;if(v->marked){v->marked=0;any_link=&v->next;}else{*any_link=v->next;v->magic=0;SwplAnyBlock*b=swpl_any_block_of(v);if(b&&b->live)b->live--;}}
  /* Reclaim arena blocks with no live values left. */
  {SwplAnyBlock **bp=&swpl_any_blocks;
   while(*bp){SwplAnyBlock*b=*bp;if(b->live){bp=&b->next;continue;}
     *bp=b->next;if(swpl_any_block_cur==b)swpl_any_block_cur=NULL;free(b);}}
  /* First pass: detach ownership edges from unreachable objects to objects that
     remain live. Do this before freeing anything, so no edge points into freed
     memory while the heap is being swept. */
  for(SwplObject*o=heap_head;o;o=o->next)if(!o->marked&&o->klass&&o->klass->gc){
    for(size_t i=0;i<o->klass->gc->field_count;i++){
      size_t off=o->klass->gc->pointer_offsets[i];
      if(off<=o->klass->instance_size&&sizeof(SwplObject*)<=o->klass->instance_size-off){
        SwplObject*child=NULL;memcpy(&child,o->payload+off,sizeof(child));
        child=swpl_find_heap_object(child);
        if(child&&child->marked&&child->ref_count)child->ref_count--;
      }
    }
  }
  SwplObject **link=&heap_head;size_t bytes=0;
  while(*link){SwplObject*o=*link;if(o->marked){o->marked=0;bytes+=sizeof(*o)+o->klass->instance_size;link=&o->next;}else{*link=o->next;swpl_ptrset_remove(&swpl_object_index,o);free(o);live_count--;}}
  allocated_bytes=bytes;next_gc=allocated_bytes>SIZE_MAX/2?SIZE_MAX:allocated_bytes*2;if(next_gc<1024u*1024u)next_gc=1024u*1024u;
  /* If the object index grew far beyond the surviving live set (tombstone
   * pressure across allocation epochs), shrink it so retained memory
   * tracks the live heap instead of the historical allocation peak. */
  if(swpl_object_index.cap>16384&&swpl_object_index.len<swpl_object_index.cap/8){
    (void)swpl_ptrset_rehash(&swpl_object_index,swpl_ptrset_fit_cap(swpl_object_index.len));
  }
}
size_t swpl_gc_live_objects(void){return live_count;}
int64_t swpl_object_call(SwplObject*o,const char*name,const int64_t*args,size_t argc){
  if(!o||!name){swpl_exception_raise_named("AttributeError","method call on null object");return 0;}
  for(const SwplClass*k=o->klass;k;k=k->base){const SwplVTable*v=k->vtable;if(!v)continue;
    for(size_t i=0;i<v->method_count;i++)if(strcmp(v->method_names[i],name)==0){
      if(!v->methods[i]){swpl_exception_raise(-1,-1);return 0;}
      return v->methods[i](o,args,argc);
    }
  }
  /* A missing dynamic method is a language exception, not a process abort. */
  char message[256];(void)snprintf(message,sizeof(message),"object of class %s has no method '%s'",o->klass&&o->klass->name?o->klass->name:"<unknown>",name);
  swpl_exception_raise_named("AttributeError",message);return 0;
}


/* Native core/collections standard library. */
int64_t swpl_abs_i64(int64_t x){if(x==INT64_MIN){swpl_exception_raise_named("OverflowError","integer absolute-value overflow");return 0;}return x<0?-x:x;}
int64_t swpl_min_i64(int64_t a,int64_t b){return a<b?a:b;}
int64_t swpl_max_i64(int64_t a,int64_t b){return a>b?a:b;}
int64_t swpl_floor_div_i64(int64_t a,int64_t b){
  if(b==0){swpl_exception_raise_named("ZeroDivisionError","integer division or modulo by zero");return 0;}
  if(a==INT64_MIN&&b==-1){swpl_exception_raise_named("OverflowError","integer division overflow");return 0;}
  int64_t q=a/b,r=a%b;
  if(r!=0&&((r<0)!=(b<0)))q--;
  return q;
}
int64_t swpl_floor_mod_i64(int64_t a,int64_t b){
  if(b==0){swpl_exception_raise_named("ZeroDivisionError","integer division or modulo by zero");return 0;}
  if(a==INT64_MIN&&b==-1)return 0;
  int64_t r=a%b;
  if(r!=0&&((r<0)!=(b<0)))r+=b;
  return r;
}
double swpl_floor_mod_f64(double a,double b){
  if(b==0.0){swpl_exception_raise_named("ZeroDivisionError","float modulo");return 0.0;}
  double r=fmod(a,b);
  if(r!=0.0&&signbit(r)!=signbit(b))r+=b;
  return r==0.0?copysign(0.0,b):r;
}
static int swpl_checked_mul_i64(int64_t a,int64_t b,int64_t*out){
  if(a==0||b==0){*out=0;return 1;}
  if((a==-1&&b==INT64_MIN)||(b==-1&&a==INT64_MIN))return 0;
  if(a>0){
    if((b>0&&a>INT64_MAX/b)||(b<0&&b<INT64_MIN/a))return 0;
  }else{
    if((b>0&&a<INT64_MIN/b)||(b<0&&a<INT64_MAX/b))return 0;
  }
  *out=a*b;return 1;
}
int64_t swpl_pow_i64(int64_t base,int64_t exponent){
  if(exponent<0){swpl_exception_raise_named("ValueError","integer exponent must be non-negative");return 0;}
  int64_t result=1;
  while(exponent){
    if(exponent&1){if(!swpl_checked_mul_i64(result,base,&result)){swpl_exception_raise_named("OverflowError","integer exponentiation overflow");return 0;}}
    exponent>>=1;
    if(exponent&&!swpl_checked_mul_i64(base,base,&base)){swpl_exception_raise_named("OverflowError","integer exponentiation overflow");return 0;}
  }
  return result;
}
double swpl_pow_f64(double base,double exponent){
  errno=0;
  double result=pow(base,exponent);
  if(errno==EDOM||(isnan(result)&&!isnan(base)&&!isnan(exponent))){swpl_exception_raise_named("ValueError","invalid floating-point exponentiation");return 0.0;}
  if(errno==ERANGE||(isinf(result)&&isfinite(base)&&isfinite(exponent))){swpl_exception_raise_named("OverflowError","floating-point exponentiation overflow");return 0.0;}
  return result;
}
void *swpl_list_new(void){swpl_register_shutdown();SwplNativeList*l=swpl_list_alloc();if(!l){swpl_exception_raise_named("MemoryError","unable to allocate list");return NULL;}l->magic=SWPL_LIST_MAGIC;l->next=swpl_lists;swpl_lists=l;return l;}
void swpl_list_push(void *p,int64_t value){SwplNativeList*l=(SwplNativeList*)p;if(!l){swpl_exception_raise_named("TypeError","list operation on null value");return;}if(l->len==l->cap){if(l->cap>SIZE_MAX/2/sizeof(int64_t)){swpl_exception_raise_named("OverflowError","list capacity overflow");return;}size_t c=l->cap?l->cap*2:8;int64_t*n=(int64_t*)realloc(l->items,c*sizeof(int64_t));if(!n){swpl_exception_raise_named("MemoryError","unable to grow list");return;}l->items=n;l->cap=c;}SwplObject*object=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)value);if(object&&!swpl_object_retain(object))return;l->items[l->len++]=value;}
int64_t swpl_list_pop(void*p){SwplNativeList*l=(SwplNativeList*)p;if(!l){swpl_exception_raise_named("TypeError","list operation on null value");return 0;}if(!l->len){swpl_exception_raise_named("IndexError","pop from empty list");return 0;}return l->items[--l->len];}
int64_t swpl_list_len(void*p){SwplNativeList*l=(SwplNativeList*)p;return l?(int64_t)l->len:0;}
void swpl_print_int_list(void*p){SwplNativeList*l=(SwplNativeList*)p;if(!l){swpl_exception_raise_named("TypeError","cannot print a null list");return;}putchar(l->is_tuple?'(':'[');for(size_t i=0;i<l->len;i++){if(i)fputs(", ",stdout);printf("%" PRId64,l->items[i]);}if(l->is_tuple&&l->len==1)putchar(',');puts(l->is_tuple?")":"]");}
int64_t swpl_list_get(void*p,int64_t i){SwplNativeList*l=(SwplNativeList*)p;if(!l){swpl_exception_raise_named("TypeError","list operation on null value");return 0;}if(i<0)i+=(int64_t)l->len;if(i<0||(uint64_t)i>=l->len){swpl_exception_raise_named("IndexError","list index out of range");return 0;}int64_t value=l->items[(size_t)i];SwplObject*object=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)value);if(object&&!swpl_object_retain(object))return 0;return value;}
void swpl_list_set(void*p,int64_t i,int64_t value){SwplNativeList*l=(SwplNativeList*)p;if(!l){swpl_exception_raise_named("TypeError","list operation on null value");return;}if(i<0)i+=(int64_t)l->len;if(i<0||(uint64_t)i>=l->len){swpl_exception_raise_named("IndexError","list index out of range");return;}size_t at=(size_t)i;int64_t old=l->items[at];if(old==value)return;SwplObject*next=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)value);if(next&&!swpl_object_retain(next))return;l->items[at]=value;SwplObject*previous=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)old);if(previous&&previous->ref_count)previous->ref_count--; }
void *swpl_range_list(int64_t start,int64_t end,int64_t inclusive){
  void *list=swpl_list_new();if(!list)return NULL;
  if(start>end||(!inclusive&&start==end))return list;
  for(int64_t value=start;;){
    swpl_list_push(list,value);
    if(swpl_exception_pending()||value==end||value==INT64_MAX)break;
    if(!inclusive&&value+1==end)break;
    value++;
  }
  return list;
}
/* Python `range(start, stop, step)`: exclusive stop, either direction.
 * Separate entry point so the historical `swpl_range_list` ABI (whose
 * third argument is an inclusive flag for `a..=b`) is unchanged. */
void *swpl_range_list_step(int64_t start,int64_t end,int64_t step){
  if(step==0){swpl_exception_raise_named("ValueError","range() arg 3 must not be zero");return NULL;}
  void *list=swpl_list_new();if(!list)return NULL;
  int64_t value=start;
  while(step>0?value<end:value>end){
    swpl_list_push(list,value);
    if(swpl_exception_pending())break;
    if(step>0&&value>INT64_MAX-step)break;
    if(step<0&&value<INT64_MIN-step)break;
    value+=step;
  }
  return list;
}

static uint64_t swpl_map_hash_i64(int64_t x){uint64_t z=(uint64_t)x;z^=z>>30;z*=UINT64_C(0xbf58476d1ce4e5b9);z^=z>>27;z*=UINT64_C(0x94d049bb133111eb);z^=z>>31;return z;}
static uint64_t swpl_map_hash_str(int64_t id){
  const char *s=swpl_string_lookup(id);
  if(!s){swpl_exception_raise_named("ValueError","invalid string key identifier");return 0;}
  /* Registered strings carry their intern hash, so key hashing is O(1)
   * instead of a rescan per insert/lookup/rehash. */
  if(id>=0&&(uint64_t)id<string_hash_by_id_cap&&string_hash_by_id[(size_t)id]&&(uint64_t)id<string_by_id_cap&&string_by_id[(size_t)id]==s)return string_hash_by_id[(size_t)id];
  uint64_t hash=swpl_string_hash_of_len(s,swpl_cached_bytelen(id,s));
  swpl_string_cache_hash(id,s,hash);return hash;
}
static uint64_t swpl_map_hash(const SwplNativeMap*m,int64_t key){return m->key_kind==2?swpl_map_hash_str(key):swpl_map_hash_i64(key);}
static int swpl_map_key_equal(const SwplNativeMap*m,int64_t a,int64_t b){if(a==b)return 1;if(m->key_kind!=2)return 0;/* Interned strings: equal content implies equal id, so unequal ids are unequal unless two ids were registered with identical text (fallback strcmp). */const char*x=swpl_string_lookup(a),*y=swpl_string_lookup(b);return x&&y&&(x==y||strcmp(x,y)==0);}
static int swpl_map_prepare_kind(SwplNativeMap*m,unsigned char kind){if(!m->key_kind){m->key_kind=kind;return 1;}if(m->key_kind!=kind){swpl_exception_raise_named("TypeError","map keys must use a consistent key type");return 0;}return 1;}
static int swpl_map_rehash(SwplNativeMap*m,size_t capacity){SwplMapEntry*n=(SwplMapEntry*)calloc(capacity,sizeof(*n));if(!n){swpl_exception_raise_named("MemoryError","unable to grow map");return 0;}for(size_t i=0;i<m->cap;i++)if(m->entries[i].used){size_t at=(size_t)(swpl_map_hash(m,m->entries[i].key)&(capacity-1));while(n[at].used)at=(at+1)&(capacity-1);n[at]=m->entries[i];}free(m->entries);m->entries=n;m->cap=capacity;return 1;}
void *swpl_map_new(void){swpl_register_shutdown();SwplNativeMap*m=swpl_map_alloc();if(!m){swpl_exception_raise_named("MemoryError","unable to allocate map");return NULL;}m->magic=SWPL_MAP_MAGIC;m->next=swpl_maps;swpl_maps=m;if(!swpl_map_rehash(m,8)){swpl_maps=m->next;free(m->entries);m->magic=0;swpl_map_release(m);return NULL;}return m;}
static void swpl_map_set_key(SwplNativeMap*m,int64_t key,int64_t value,unsigned char key_kind){if(!m){swpl_exception_raise_named("TypeError","map operation on null value");return;}if(!swpl_map_prepare_kind(m,key_kind))return;if(key_kind==2&&!swpl_string_lookup(key)){swpl_exception_raise_named("ValueError","invalid string key identifier");return;}size_t at=(size_t)(swpl_map_hash(m,key)&(m->cap-1));while(m->entries[at].used&&!swpl_map_key_equal(m,m->entries[at].key,key))at=(at+1)&(m->cap-1);if(m->entries[at].used){int64_t old=m->entries[at].value;if(old==value)return;SwplObject*next=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)value);if(next&&!swpl_object_retain(next))return;m->entries[at].value=value;SwplObject*previous=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)old);if(previous&&previous->ref_count)previous->ref_count--;return;}if((m->len+1)*2>=m->cap){if(m->cap>SIZE_MAX/2/sizeof(SwplMapEntry)){swpl_exception_raise_named("OverflowError","map capacity overflow");return;}if(!swpl_map_rehash(m,m->cap*2))return;at=(size_t)(swpl_map_hash(m,key)&(m->cap-1));while(m->entries[at].used)at=(at+1)&(m->cap-1);}SwplObject*next=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)value);if(next&&!swpl_object_retain(next))return;m->entries[at].used=1;m->entries[at].key=key;m->entries[at].value=value;m->len++;}
static int64_t swpl_map_get_key(SwplNativeMap*m,int64_t key,unsigned char key_kind){if(!m){swpl_exception_raise_named("TypeError","map operation on null value");return 0;}if(!swpl_map_prepare_kind(m,key_kind))return 0;if(key_kind==2&&!swpl_string_lookup(key)){swpl_exception_raise_named("ValueError","invalid string key identifier");return 0;}size_t at=(size_t)(swpl_map_hash(m,key)&(m->cap-1));size_t start=at;while(m->entries[at].used){if(swpl_map_key_equal(m,m->entries[at].key,key)){int64_t value=m->entries[at].value;SwplObject*object=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)value);if(object&&!swpl_object_retain(object))return 0;return value;}at=(at+1)&(m->cap-1);if(at==start)break;}swpl_exception_raise_named("KeyError","map key not found");return 0;}
static size_t swpl_map_find_key(SwplNativeMap*m,int64_t key,unsigned char key_kind){if(!m){swpl_exception_raise_named("TypeError","map operation on null value");return SIZE_MAX;}if(!swpl_map_prepare_kind(m,key_kind))return SIZE_MAX;if(key_kind==2&&!swpl_string_lookup(key)){swpl_exception_raise_named("ValueError","invalid string key identifier");return SIZE_MAX;}size_t at=(size_t)(swpl_map_hash(m,key)&(m->cap-1));size_t start=at;while(m->entries[at].used){if(swpl_map_key_equal(m,m->entries[at].key,key))return at;at=(at+1)&(m->cap-1);if(at==start)break;}return SIZE_MAX;}
static int64_t swpl_map_contains_key(SwplNativeMap*m,int64_t key,unsigned char key_kind){size_t at=swpl_map_find_key(m,key,key_kind);return at!=SIZE_MAX;}
static int64_t swpl_map_remove_key(SwplNativeMap*m,int64_t key,unsigned char key_kind){size_t hole=swpl_map_find_key(m,key,key_kind);if(hole==SIZE_MAX)return 0;SwplObject*removed=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)m->entries[hole].value);if(removed&&removed->ref_count)removed->ref_count--;size_t mask=m->cap-1;size_t scan=(hole+1)&mask;while(m->entries[scan].used){size_t ideal=(size_t)(swpl_map_hash(m,m->entries[scan].key)&mask);if(((hole-ideal)&mask)<((scan-ideal)&mask)){m->entries[hole]=m->entries[scan];hole=scan;}scan=(scan+1)&mask;}memset(&m->entries[hole],0,sizeof(m->entries[hole]));m->len--;return 1;}
void swpl_map_set(void*p,int64_t key,int64_t value){swpl_map_set_key((SwplNativeMap*)p,key,value,1);}
int64_t swpl_map_get(void*p,int64_t key){return swpl_map_get_key((SwplNativeMap*)p,key,1);}
int64_t swpl_map_contains(void*p,int64_t key){return swpl_map_contains_key((SwplNativeMap*)p,key,1);}
int64_t swpl_map_remove(void*p,int64_t key){return swpl_map_remove_key((SwplNativeMap*)p,key,1);}
void swpl_map_set_str(void*p,int64_t key_id,int64_t value){swpl_map_set_key((SwplNativeMap*)p,key_id,value,2);}
int64_t swpl_map_get_str(void*p,int64_t key_id){return swpl_map_get_key((SwplNativeMap*)p,key_id,2);}
int64_t swpl_map_contains_str(void*p,int64_t key_id){return swpl_map_contains_key((SwplNativeMap*)p,key_id,2);}
int64_t swpl_map_remove_str(void*p,int64_t key_id){return swpl_map_remove_key((SwplNativeMap*)p,key_id,2);}
void swpl_map_update(void*p,void*other){SwplNativeMap*m=(SwplNativeMap*)p;SwplNativeMap*o=(SwplNativeMap*)other;if(!m||!o){swpl_exception_raise_named("TypeError","map.update requires two maps");return;}if(m==o)return;if(m->key_kind&&o->key_kind&&m->key_kind!=o->key_kind){swpl_exception_raise_named("TypeError","map.update key types do not match");return;}if(!m->key_kind)m->key_kind=o->key_kind;/* Snapshot first: growing m may rehash m (not o), but a snapshot also guards aliasing surprises and GC movement during retains. */size_t count=o->len;if(!count)return;SwplMapEntry*saved=(SwplMapEntry*)malloc(count*sizeof(*saved));if(!saved){swpl_exception_raise_named("MemoryError","unable to allocate map.update snapshot");return;}size_t n=0;for(size_t i=0;i<o->cap&&n<count;i++)if(o->entries[i].used)saved[n++]=o->entries[i];for(size_t i=0;i<n;i++)swpl_map_set_key(m,saved[i].key,saved[i].value,o->key_kind?o->key_kind:m->key_kind);free(saved);}
/* Value conversion for cross-representation copies (map.update / list.extend
   between e.g. Map<str,str> and Map<str,any>): mode 1 boxes a raw source
   value with src_tag, mode 2 unboxes a tagged source value to raw dst_tag,
   mode 3 converts raw->raw (numeric widening/narrowing). */
static int64_t swpl_convert_copied_value(int64_t value,int64_t mode,int64_t src_tag,int64_t dst_tag){
  if(mode==1)return swpl_any_box(src_tag,value);
  if(mode==2)return swpl_any_unbox(value,dst_tag);
  if(mode==3){
    if(src_tag==1&&dst_tag==2){double d=(double)value;int64_t bits;memcpy(&bits,&d,sizeof(bits));return bits;}
    if(src_tag==2&&dst_tag==1){double d;memcpy(&d,&value,sizeof(d));return (int64_t)d;}
    if(dst_tag==3&&src_tag!=4)return value!=0;
    return value;
  }
  return value;
}
/* Collection element representations (Sec. U any<->collection audit):
 * a list/map stores elements either raw (concrete tag 1..9) or as
 * tagged dynamic values (kind SWPL_ELEM_KIND_ANY; distinct from the
 * older SWPL_ELEM_* mode enum near swpl_box_elem). Typed code binds a
 * List<Node> through `any` to List<any> (or the reverse) must rebox
 * every element, otherwise raw object pointers are read where tagged
 * boxes are expected (and vice versa). elem_kind/value_kind record
 * the stored representation; 0 = unknown (runtime-built lists), where
 * pointer-kind elements are classified by registry probe and scalar
 * slots keep their bits (int is the scalar default when boxing).
 * swpl_list_rebox/swpl_map_rebox return the SAME container when no
 * element needs conversion (identity/aliasing preserved). */
#define SWPL_ELEM_KIND_ANY 10
void swpl_list_set_elem_kind(void *p,int64_t kind){SwplNativeList*l=swpl_find_native_list(p);if(l&&(kind>=1&&kind<=SWPL_ELEM_KIND_ANY))l->elem_kind=(unsigned char)kind;}
void swpl_list_note_elem_kind(void *p,int64_t kind){SwplNativeList*l=swpl_find_native_list(p);if(l&&!l->elem_kind&&kind>=1&&kind<=SWPL_ELEM_KIND_ANY)l->elem_kind=(unsigned char)kind;}
void swpl_map_set_value_kind(void *p,int64_t kind){SwplNativeMap*m=swpl_find_native_map(p);if(m&&(kind>=1&&kind<=SWPL_ELEM_KIND_ANY))m->value_kind=(unsigned char)kind;}
void swpl_map_note_value_kind(void *p,int64_t kind){SwplNativeMap*m=swpl_find_native_map(p);if(m&&!m->value_kind&&kind>=1&&kind<=SWPL_ELEM_KIND_ANY)m->value_kind=(unsigned char)kind;}
static int swpl_probe_raw_tag(int64_t v){
  const void *ptr=(const void*)(uintptr_t)(uint64_t)v;
  if(swpl_find_heap_object(ptr))return SWPL_ANY_OBJECT;
  if(swpl_find_native_list(ptr))return SWPL_ANY_LIST;
  if(swpl_find_native_map(ptr))return SWPL_ANY_MAP;
  return 0;
}
static int64_t swpl_rebox_value(int64_t v,int src_kind,int dst_kind,int *changed){
  const void *ptr=(const void*)(uintptr_t)(uint64_t)v;
  if(src_kind==SWPL_ELEM_KIND_ANY||(src_kind==0&&swpl_find_any_value(ptr))){
    if(dst_kind==SWPL_ELEM_KIND_ANY)return v;
    *changed=1;return swpl_any_unbox(v,dst_kind);
  }
  if(src_kind!=0&&src_kind==dst_kind)return v;
  if(dst_kind==SWPL_ELEM_KIND_ANY){
    int tag=src_kind?src_kind:swpl_probe_raw_tag(v);
    if(!tag)tag=SWPL_ANY_INT;
    *changed=1;return swpl_any_box(tag,v);
  }
  if(src_kind!=0){*changed=1;return swpl_convert_copied_value(v,3,src_kind,dst_kind);}
  int probe=swpl_probe_raw_tag(v);
  if(probe&&probe!=dst_kind){swpl_exception_raise_named("TypeError","dynamic value has an incompatible type");*changed=1;return 0;}
  return v;
}
void *swpl_list_rebox(void *p,int64_t dst_kind){
  SwplNativeList *l=swpl_find_native_list(p);
  if(!l){swpl_exception_raise_named("TypeError","list operation on null value");return NULL;}
  if(dst_kind<1||dst_kind>SWPL_ELEM_KIND_ANY){swpl_exception_raise_named("TypeError","invalid list element kind");return NULL;}
  int src=l->elem_kind;
  if(src==(int)dst_kind)return p;
  if(!l->len){if(!src)l->elem_kind=(unsigned char)dst_kind;return p;}
  int64_t *copy=(int64_t*)malloc(l->len*sizeof(int64_t));
  if(!copy){swpl_exception_raise_named("MemoryError","unable to copy list");return NULL;}
  memcpy(copy,l->items,l->len*sizeof(int64_t));
  int changed=0;
  for(size_t i=0;i<l->len;i++){int c=0;copy[i]=swpl_rebox_value(copy[i],src,(int)dst_kind,&c);changed|=c;if(swpl_exception_pending()){free(copy);return NULL;}}
  if(!changed){free(copy);if(!src)l->elem_kind=(unsigned char)dst_kind;return p;}
  void *out=swpl_list_new();if(!out){free(copy);return NULL;}
  SwplNativeList *o=(SwplNativeList*)out;o->elem_kind=(unsigned char)dst_kind;
  for(size_t i=0;i<l->len;i++){swpl_list_push(out,copy[i]);if(swpl_exception_pending()){free(copy);return NULL;}}
  free(copy);return out;
}
void *swpl_map_rebox(void *p,int64_t dst_key_tag,int64_t dst_val_kind){
  SwplNativeMap *m=swpl_find_native_map(p);
  if(!m){swpl_exception_raise_named("TypeError","map operation on null value");return NULL;}
  if(dst_val_kind<1||dst_val_kind>SWPL_ELEM_KIND_ANY){swpl_exception_raise_named("TypeError","invalid map value kind");return NULL;}
  if(!m->len){if(!m->value_kind)m->value_kind=(unsigned char)dst_val_kind;return p;}
  int src_val=m->value_kind;
  int src_key_tag=m->key_kind==1?SWPL_ANY_INT:m->key_kind==2?SWPL_ANY_STR:0;
  SwplMapEntry *saved=(SwplMapEntry*)malloc(m->cap*sizeof(SwplMapEntry));
  if(!saved){swpl_exception_raise_named("MemoryError","unable to copy map");return NULL;}
  size_t n=0;for(size_t i=0;i<m->cap;i++)if(m->entries[i].used)saved[n++]=m->entries[i];
  int changed=0;int key_target=(dst_key_tag==SWPL_ELEM_KIND_ANY)?src_key_tag:(int)dst_key_tag;
  if(dst_key_tag!=SWPL_ELEM_KIND_ANY&&dst_key_tag!=0&&src_key_tag!=0&&src_key_tag!=(int)dst_key_tag)changed=1;
  for(size_t i=0;i<n;i++){
    int c=0;
    if(dst_key_tag!=SWPL_ELEM_KIND_ANY){saved[i].key=swpl_rebox_value(saved[i].key,src_key_tag,key_target,&c);changed|=c;if(swpl_exception_pending()){free(saved);return NULL;}}
    c=0;saved[i].value=swpl_rebox_value(saved[i].value,src_val,(int)dst_val_kind,&c);changed|=c;if(swpl_exception_pending()){free(saved);return NULL;}
  }
  if(!changed){free(saved);if(!m->value_kind)m->value_kind=(unsigned char)dst_val_kind;return p;}
  void *out=swpl_map_new();if(!out){free(saved);return NULL;}
  SwplNativeMap *o=(SwplNativeMap*)out;o->value_kind=(unsigned char)dst_val_kind;
  unsigned char set_kind=key_target==SWPL_ANY_STR?2:key_target==SWPL_ANY_INT?1:(m->key_kind?m->key_kind:1);
  for(size_t i=0;i<n;i++){swpl_map_set_key(o,saved[i].key,saved[i].value,set_kind);if(swpl_exception_pending()){free(saved);return NULL;}}
  free(saved);return out;
}
void swpl_map_update_mode(void*p,void*other,int64_t mode,int64_t src_tag,int64_t dst_tag){SwplNativeMap*m=(SwplNativeMap*)p;SwplNativeMap*o=(SwplNativeMap*)other;if(!m||!o){swpl_exception_raise_named("TypeError","map.update requires two maps");return;}if(m->key_kind&&o->key_kind&&m->key_kind!=o->key_kind){swpl_exception_raise_named("TypeError","map.update key types do not match");return;}if(!m->key_kind)m->key_kind=o->key_kind;size_t count=o->len;if(!count)return;SwplMapEntry*saved=(SwplMapEntry*)malloc(count*sizeof(*saved));if(!saved){swpl_exception_raise_named("MemoryError","unable to allocate map.update snapshot");return;}size_t n=0;for(size_t i=0;i<o->cap&&n<count;i++)if(o->entries[i].used)saved[n++]=o->entries[i];for(size_t i=0;i<n;i++){int64_t converted=swpl_convert_copied_value(saved[i].value,mode,src_tag,dst_tag);if(swpl_exception_pending())break;swpl_map_set_key(m,saved[i].key,converted,o->key_kind?o->key_kind:m->key_kind);}free(saved);}
int64_t swpl_map_len(void*p){SwplNativeMap*m=(SwplNativeMap*)p;return m?(int64_t)m->len:0;}
int64_t swpl_map_key_at(void*p,int64_t index){SwplNativeMap*m=(SwplNativeMap*)p;if(!m){swpl_exception_raise_named("TypeError","map operation on null value");return 0;}if(index<0||(uint64_t)index>=m->len){swpl_exception_raise_named("IndexError","map iteration index out of range");return 0;}size_t seen=0;for(size_t i=0;i<m->cap;i++)if(m->entries[i].used){if(seen==(size_t)index)return m->entries[i].key;seen++;}swpl_exception_raise_named("RuntimeError","map iteration metadata is inconsistent");return 0;}


int64_t swpl_input_str_id(void){char*s=swpl_input_line();if(!s)return -1;if(next_string_id==INT64_MAX){free(s);swpl_exception_raise_named("OverflowError","string identifier space exhausted");return -1;}swpl_register_shutdown();return swpl_string_store_owned(s);}
static size_t swpl_utf8_codepoint_width(const unsigned char *text){
  unsigned char first=text[0];
  if(first<0x80)return 1;
  if(first>=0xc2&&first<=0xdf&&text[1]>=0x80&&text[1]<=0xbf)return 2;
  if(first>=0xe0&&first<=0xef&&text[1]>=0x80&&text[1]<=0xbf&&text[2]>=0x80&&text[2]<=0xbf){
    if(first==0xe0&&text[1]<0xa0)return 0;
    if(first==0xed&&text[1]>=0xa0)return 0;
    return 3;
  }
  if(first>=0xf0&&first<=0xf4&&text[1]>=0x80&&text[1]<=0xbf&&text[2]>=0x80&&text[2]<=0xbf&&text[3]>=0x80&&text[3]<=0xbf){
    if(first==0xf0&&text[1]<0x90)return 0;
    if(first==0xf4&&text[1]>0x8f)return 0;
    return 4;
  }
  return 0;
}
static int64_t swpl_string_codepoint_length(const unsigned char *text){
  /* ASCII fast path: one tight scan, no per-character call. */
  const unsigned char *scan=text;
  while(*scan&&*scan<0x80)scan++;
  if(!*scan)return (int64_t)(scan-text);
  int64_t length=(int64_t)(scan-text);
  text=scan;
  while(*text){
    size_t width=swpl_utf8_codepoint_width(text);
    if(width==0){swpl_exception_raise_named("UnicodeError","string contains invalid UTF-8");return -1;}
    text+=width;
    if(length==INT64_MAX){swpl_exception_raise_named("OverflowError","string length exceeds integer range");return -1;}
    length++;
  }
  return length;
}
/* Codepoint length with memoization in `string_cplen_by_id` (only
 * successful counts are cached, so invalid UTF-8 still raises on every
 * call exactly as before). */
static int64_t swpl_string_cached_cplen(int64_t id,const char*value){
  if(id>=0&&(uint64_t)id<string_by_id_cap&&string_cplen_by_id&&string_by_id[id]==value){
    if(string_cplen_by_id[id]>=0)return string_cplen_by_id[id];
    int64_t cp=swpl_string_codepoint_length((const unsigned char*)value);
    if(cp>=0)string_cplen_by_id[id]=cp;
    return cp;
  }
  return swpl_string_codepoint_length((const unsigned char*)value);
}
int64_t swpl_str_len_id(int64_t id){
  const char*value=swpl_string_lookup(id);
  if(!value){swpl_exception_raise_named("ValueError","invalid string identifier in length operation");return -1;}
  return swpl_string_cached_cplen(id,value);
}
int64_t swpl_string_compare_id(int64_t left_id,int64_t right_id){
  const char*left=swpl_string_lookup(left_id);
  const char*right=swpl_string_lookup(right_id);
  if(!left||!right){swpl_exception_raise_named("ValueError","invalid string identifier in comparison");return 0;}
  if(swpl_string_cached_cplen(left_id,left)<0)return 0;
  if(swpl_string_cached_cplen(right_id,right)<0)return 0;
  int order=strcmp(left,right);
  return order<0?-1:order>0?1:0;
}
int64_t swpl_str_index_id(int64_t id,int64_t index){
  const char*value=swpl_string_lookup(id);
  if(!value){swpl_exception_raise_named("ValueError","invalid string identifier in index operation");return -1;}
  const unsigned char*cursor=(const unsigned char*)value;
  int64_t length=swpl_string_cached_cplen(id,value);
  if(length<0)return -1;
  if(index<0){if(index < -length){swpl_exception_raise_named("IndexError","string index out of range");return -1;}index+=length;}
  if(index<0||index>=length){swpl_exception_raise_named("IndexError","string index out of range");return -1;}
  size_t width;
  if(id>=0&&(uint64_t)id<string_by_id_cap&&string_bytelen_by_id&&string_by_id[id]==value&&(size_t)length==string_bytelen_by_id[id]){
    /* ASCII fast path: codepoint index == byte index, so indexing is
     * O(1) instead of an O(index) codepoint walk plus a full length
     * rescan per access. */
    cursor+=index;width=1;
  }else{
    /* Single-entry walk cache: sequential iteration s[0], s[1], ... over a
     * long non-ASCII string otherwise re-walks from the start per access
     * (O(n^2) total). Validated by (id, value pointer); interned strings are
     * never freed before shutdown, so the cached cursor stays inside the
     * allocation. Random access falls back to the full walk. */
    static int64_t cached_id=-1;static const char *cached_value=NULL;static int64_t cached_index=0;static const unsigned char *cached_cursor=NULL;
    if(id==cached_id&&value==cached_value&&cached_cursor&&index>=cached_index){
      cursor=cached_cursor;
      for(int64_t position=cached_index;position<index;position++)cursor+=swpl_utf8_codepoint_width(cursor);
    }else{
      for(int64_t position=0;position<index;position++)cursor+=swpl_utf8_codepoint_width(cursor);
    }
    width=swpl_utf8_codepoint_width(cursor);
    cached_id=id;cached_value=value;cached_index=index;cached_cursor=cursor;
  }
  char character[5];
  memcpy(character,cursor,width);character[width]='\0';
  return swpl_string_store_borrowed_len(character,width);
}

/* Dynamic `any` access: len/index/iteration dispatch on the boxed tag.
 * Results are boxed `any` values; on error an exception is raised and
 * 0 (NULL) is returned so callers route to the enclosing handler. */
static const char *swpl_any_tag_name(int tag){
  switch(tag){case SWPL_ANY_INT:return "int";case SWPL_ANY_FLOAT:return "float";case SWPL_ANY_BOOL:return "bool";case SWPL_ANY_STR:return "str";case SWPL_ANY_NONE:return "NoneType";case SWPL_ANY_OBJECT:return "object";case SWPL_ANY_LIST:return "list";case SWPL_ANY_MAP:return "map";case SWPL_ANY_FUNCTION:return "function";default:return "value";}
}
static int64_t swpl_dynamic_element_box(int64_t raw,int stored_kind){
  if(swpl_exception_pending())return 0;
  int changed=0;int64_t boxed=swpl_rebox_value(raw,stored_kind,SWPL_ELEM_KIND_ANY,&changed);
  if(swpl_exception_pending())return 0;
  return boxed;
}
int64_t swpl_dynamic_any_len(int64_t value){
  SwplAnyValue*v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  if(!v){swpl_exception_raise_named("TypeError","len() argument is not a dynamic value");return 0;}
  switch(v->tag){
    case SWPL_ANY_STR:return swpl_str_len_id(v->payload);
    case SWPL_ANY_LIST:return swpl_list_len((void*)(uintptr_t)(uint64_t)v->payload);
    case SWPL_ANY_MAP:return swpl_map_len((void*)(uintptr_t)(uint64_t)v->payload);
    default:{char msg[96];snprintf(msg,sizeof msg,"object of type '%s' has no len()",swpl_any_tag_name(v->tag));swpl_exception_raise_named("TypeError",msg);return 0;}
  }
}
static int64_t swpl_dynamic_any_index_int(int64_t value,int64_t index){
  SwplAnyValue*v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  if(!v){swpl_exception_raise_named("TypeError","value is not indexable");return 0;}
  if(v->tag==SWPL_ANY_LIST){
    SwplNativeList*l=(SwplNativeList*)(uintptr_t)(uint64_t)v->payload;
    if(!l){swpl_exception_raise_named("TypeError","list operation on null value");return 0;}
    int64_t at=index;if(at<0)at+=(int64_t)l->len;
    if(at<0||(uint64_t)at>=(uint64_t)l->len){swpl_exception_raise_named("IndexError","list index out of range");return 0;}
    return swpl_dynamic_element_box(swpl_list_get(l,at),l->elem_kind);
  }
  if(v->tag==SWPL_ANY_STR){
    int64_t id=swpl_str_index_id(v->payload,index);
    if(swpl_exception_pending())return 0;
    return swpl_any_box(SWPL_ANY_STR,id);
  }
  if(v->tag==SWPL_ANY_MAP){
    SwplNativeMap*m=(SwplNativeMap*)(uintptr_t)(uint64_t)v->payload;
    if(!m){swpl_exception_raise_named("TypeError","map operation on null value");return 0;}
    if(m->key_kind==2){swpl_exception_raise_named("TypeError","map keys are strings, not int");return 0;}
    int64_t raw=swpl_map_get(m,index);
    if(swpl_exception_pending())return 0;
    return swpl_dynamic_element_box(raw,m->value_kind);
  }
  {char msg[96];snprintf(msg,sizeof msg,"'%s' object is not subscriptable",swpl_any_tag_name(v->tag));swpl_exception_raise_named("TypeError",msg);return 0;}
}
static int64_t swpl_dynamic_any_index_str(int64_t value,int64_t key_id){
  SwplAnyValue*v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  if(!v){swpl_exception_raise_named("TypeError","value is not indexable");return 0;}
  if(v->tag==SWPL_ANY_MAP){
    SwplNativeMap*m=(SwplNativeMap*)(uintptr_t)(uint64_t)v->payload;
    if(!m){swpl_exception_raise_named("TypeError","map operation on null value");return 0;}
    if(m->key_kind==1){swpl_exception_raise_named("TypeError","map keys are integers, not str");return 0;}
    int64_t raw=swpl_map_get_str(m,key_id);
    if(swpl_exception_pending())return 0;
    return swpl_dynamic_element_box(raw,m->value_kind);
  }
  {char msg[96];snprintf(msg,sizeof msg,"'%s' object is not subscriptable with a string key",swpl_any_tag_name(v->tag));swpl_exception_raise_named("TypeError",msg);return 0;}
}
int64_t swpl_dynamic_any_subscript(int64_t value,int64_t key){
  SwplAnyValue*k=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)key);
  if(!k){swpl_exception_raise_named("TypeError","indices must be integers or strings");return 0;}
  if(k->tag==SWPL_ANY_INT)return swpl_dynamic_any_index_int(value,k->payload);
  if(k->tag==SWPL_ANY_STR)return swpl_dynamic_any_index_str(value,k->payload);
  swpl_exception_raise_named("TypeError","indices must be integers or strings");return 0;
}
int64_t swpl_dynamic_any_set_item(int64_t value,int64_t key,int64_t val){
  SwplAnyValue*v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  SwplAnyValue*k=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)key);
  if(!v){swpl_exception_raise_named("TypeError","value does not support item assignment");return 0;}
  if(!k){swpl_exception_raise_named("TypeError","indices must be integers or strings");return 0;}
  if(v->tag==SWPL_ANY_LIST){
    SwplNativeList*l=(SwplNativeList*)(uintptr_t)(uint64_t)v->payload;
    if(!l){swpl_exception_raise_named("TypeError","list operation on null value");return 0;}
    if(k->tag!=SWPL_ANY_INT){swpl_exception_raise_named("TypeError","list indices must be integers or slices, not str");return 0;}
    int64_t at=k->payload;if(at<0)at+=(int64_t)l->len;
    if(at<0||(uint64_t)at>=(uint64_t)l->len){swpl_exception_raise_named("IndexError","list assignment index out of range");return 0;}
    /* Store into the list's own element representation: an `any` value
     * is reboxed to elem_kind (or kept boxed when the kind is unknown). */
    int changed=0;int64_t raw=swpl_rebox_value(val,SWPL_ELEM_KIND_ANY,l->elem_kind?(int)l->elem_kind:SWPL_ELEM_KIND_ANY,&changed);
    if(swpl_exception_pending())return 0;
    swpl_list_set(l,at,raw);return 1;
  }
  if(v->tag==SWPL_ANY_MAP){
    SwplNativeMap*m=(SwplNativeMap*)(uintptr_t)(uint64_t)v->payload;
    if(!m){swpl_exception_raise_named("TypeError","map operation on null value");return 0;}
    if(k->tag==SWPL_ANY_INT){
      if(m->key_kind==2){swpl_exception_raise_named("TypeError","map keys are strings, not int");return 0;}
      int changed=0;int64_t raw=swpl_rebox_value(val,SWPL_ELEM_KIND_ANY,m->value_kind?(int)m->value_kind:SWPL_ELEM_KIND_ANY,&changed);
      if(swpl_exception_pending())return 0;
      swpl_map_set(m,k->payload,raw);return 1;
    }
    if(k->tag==SWPL_ANY_STR){
      if(m->key_kind==1){swpl_exception_raise_named("TypeError","map keys are integers, not str");return 0;}
      int changed=0;int64_t raw=swpl_rebox_value(val,SWPL_ELEM_KIND_ANY,m->value_kind?(int)m->value_kind:SWPL_ELEM_KIND_ANY,&changed);
      if(swpl_exception_pending())return 0;
      swpl_map_set_str(m,k->payload,raw);return 1;
    }
    swpl_exception_raise_named("TypeError","indices must be integers or strings");return 0;
  }
  {char msg[96];snprintf(msg,sizeof msg,"'%s' object does not support item assignment",swpl_any_tag_name(v->tag));swpl_exception_raise_named("TypeError",msg);return 0;}
}
int64_t swpl_dynamic_any_next(int64_t value,int64_t index){
  SwplAnyValue*v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  if(!v){swpl_exception_raise_named("TypeError","value is not iterable");return 0;}
  if(index<0){swpl_exception_raise_named("IndexError","iteration index out of range");return 0;}
  if(v->tag==SWPL_ANY_LIST){
    SwplNativeList*l=(SwplNativeList*)(uintptr_t)(uint64_t)v->payload;
    if(!l){swpl_exception_raise_named("TypeError","list operation on null value");return 0;}
    if((uint64_t)index>=(uint64_t)l->len){swpl_exception_raise_named("IndexError","list index out of range");return 0;}
    return swpl_dynamic_element_box(swpl_list_get(l,index),l->elem_kind);
  }
  if(v->tag==SWPL_ANY_MAP){
    SwplNativeMap*m=(SwplNativeMap*)(uintptr_t)(uint64_t)v->payload;
    if(!m){swpl_exception_raise_named("TypeError","map operation on null value");return 0;}
    if((uint64_t)index>=(uint64_t)m->len){swpl_exception_raise_named("IndexError","map iteration index out of range");return 0;}
    int64_t key=swpl_map_key_at(m,index);
    if(swpl_exception_pending())return 0;
    if(m->key_kind==2)return swpl_any_box(SWPL_ANY_STR,key);
    return swpl_any_box(SWPL_ANY_INT,key);
  }
  if(v->tag==SWPL_ANY_STR){
    int64_t id=swpl_str_index_id(v->payload,index);
    if(swpl_exception_pending())return 0;
    return swpl_any_box(SWPL_ANY_STR,id);
  }
  {char msg[96];snprintf(msg,sizeof msg,"'%s' object is not iterable",swpl_any_tag_name(v->tag));swpl_exception_raise_named("TypeError",msg);return 0;}
}

static SWPL_ALWAYS_INLINE const char *swpl_string_lookup(int64_t id){if(id>=0&&(uint64_t)id<string_by_id_cap&&string_by_id[id])return string_by_id[id];for(StringEntry*e=strings;e;e=e->next)if(e->id==id)return e->value;return NULL;}
int64_t swpl_object_call_id(SwplObject*object,int64_t method_name_id,const int64_t*args,size_t argc){
  const char *name=swpl_string_lookup(method_name_id);
  if(!name){swpl_exception_raise_named("AttributeError","invalid method-name string id");return 0;}
  return swpl_object_call(object,name,args,argc);
}
/* ---- Callable objects (bound methods, lambdas, nested fns) and
 * dynamic `any` member access. A callable wraps a function address
 * plus a context pointer: the receiver for a bound method, or the
 * capture-environment list (`List<any>`) for a lambda/nested fn. The
 * wrapped entry point takes the context as its first argument, so a
 * single indirect-call shape (`call fn(ctx, user_args...)`) serves
 * both. Plain function values stay raw addresses; generated indirect
 * calls ask `swpl_callable_is` (a heap-index probe, never a wild
 * dereference) which shape a callee value has. The context slot is
 * the one GC-traced payload field; the function-address slot is
 * deliberately untraced (code is not a heap object). */
#define SWPL_CALLABLE_TYPE_ID 4294967280u
#define SWPL_CALLABLE_MAGIC UINT64_C(0x5357504c43414c31) /* "SWPLCAL1" */
static const SwplClass *swpl_callable_class(void){
  static const size_t offsets[1]={16};
  static const SwplClass *klass;
  if(!klass)klass=swpl_class_register(SWPL_CALLABLE_TYPE_ID,"__SwplCallable",0,32,offsets,1,NULL,NULL,0);
  return klass;
}
static SwplObject *swpl_as_callable(int64_t value){
  SwplObject*o=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)value);
  if(!o||!o->klass||o->klass->type_id!=SWPL_CALLABLE_TYPE_ID)return NULL;
  uint64_t magic=0;memcpy(&magic,o->payload,sizeof(magic));
  return magic==SWPL_CALLABLE_MAGIC?o:NULL;
}
int64_t swpl_callable_new_m(int64_t context,int64_t function,int64_t method_code){
  const SwplClass *klass=swpl_callable_class();
  if(!klass){swpl_exception_raise_named("TypeError","callable class registration failed");return 0;}
  SwplObject*o=swpl_object_alloc(klass);
  if(!o)return 0;
  uint64_t magic=SWPL_CALLABLE_MAGIC;memcpy(o->payload,&magic,sizeof(magic));
  memcpy(o->payload+8,&function,sizeof(function));
  /* Through the field-setter so a heap-object context is retained. */
  swpl_object_field_set(o,16,context);
  /* method_code: 0 = closure (call fn(ctx,args...)); >0 = bound
   * instance method dispatch code `method_name_string_id + 1`;
   * -1 = static/unbound (call fn(args...) directly, no ctx). */
  memcpy(o->payload+24,&method_code,sizeof(method_code));
  return (int64_t)(uintptr_t)o;
}
int64_t swpl_callable_new(int64_t context,int64_t function){return swpl_callable_new_m(context,function,0);}
int64_t swpl_callable_is(int64_t value){return swpl_as_callable(value)?1:0;}
int64_t swpl_callable_fn(int64_t value){
  SwplObject*o=swpl_as_callable(value);if(!o)return value;
  int64_t fn=0;memcpy(&fn,o->payload+8,sizeof(fn));return fn;
}
int64_t swpl_callable_ctx(int64_t value){
  SwplObject*o=swpl_as_callable(value);if(!o)return 0;
  int64_t ctx=0;memcpy(&ctx,o->payload+16,sizeof(ctx));return ctx;
}
int64_t swpl_callable_method_code(int64_t value){
  SwplObject*o=swpl_as_callable(value);if(!o)return 0;
  int64_t code=0;memcpy(&code,o->payload+24,sizeof(code));return code;
}
/* Class field registry for dynamic `any` member access: generated
 * code registers every declared field's (class, name, offset, any
 * tag) at module init; tag 0 means the field is `any`-typed and its
 * stored payload is already a boxed dynamic value. */
typedef struct SwplFieldReg { char *class_name,*field_name; size_t offset; int64_t tag; struct SwplFieldReg *next; } SwplFieldReg;
static SwplFieldReg *swpl_field_regs;
static char *swpl_dup_cstr(const char *s){size_t n=strlen(s)+1;char*p=(char*)malloc(n);if(p)memcpy(p,s,n);return p;}
void swpl_class_field_register(const char *class_name,const char *field_name,int64_t offset,int64_t tag){
  if(!class_name||!field_name||offset<0)return;
  for(SwplFieldReg*r=swpl_field_regs;r;r=r->next)if(!strcmp(r->class_name,class_name)&&!strcmp(r->field_name,field_name))return;
  SwplFieldReg*r=(SwplFieldReg*)calloc(1,sizeof(*r));if(!r)return;
  r->class_name=swpl_dup_cstr(class_name);r->field_name=swpl_dup_cstr(field_name);
  if(!r->class_name||!r->field_name){free(r->class_name);free(r->field_name);free(r);return;}
  r->offset=(size_t)offset;r->tag=tag;r->next=swpl_field_regs;swpl_field_regs=r;
}
static SwplFieldReg *swpl_find_field(SwplObject*o,const char *field){
  for(const SwplClass*k=o?o->klass:NULL;k;k=k->base){
    if(!k->name)continue;
    for(SwplFieldReg*r=swpl_field_regs;r;r=r->next)if(!strcmp(r->class_name,k->name)&&!strcmp(r->field_name,field))return r;
  }
  return NULL;
}
static SwplObject *swpl_any_as_object(int64_t receiver){
  SwplAnyValue*v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)receiver);
  if(v){
    if(v->tag!=SWPL_ANY_OBJECT){swpl_exception_raise_named("TypeError","member access on a non-object dynamic value");return NULL;}
    return swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)v->payload);
  }
  return swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)receiver);
}
int64_t swpl_any_member_get(int64_t receiver,int64_t field_id){
  /* `a.call` on a dynamic value holding a function/callable is the
   * value itself (explicit call spelling), for both raw function
   * addresses (tag FUNCTION) and callable objects (bound methods /
   * closures). Checked before the object-field path, which would
   * raise "member access on a non-object" for tag FUNCTION. */
  {
    const char *call_name=swpl_string_lookup(field_id);
    if(call_name&&!strcmp(call_name,"call")){
      SwplAnyValue*v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)receiver);
      int64_t payload=v?v->payload:receiver;
      if((v&&v->tag==SWPL_ANY_FUNCTION)||swpl_as_callable(payload)){
        return v?receiver:swpl_any_box(SWPL_ANY_FUNCTION,payload);
      }
    }
  }
  SwplObject*o=swpl_any_as_object(receiver);
  if(!o){if(!swpl_exception_pending())swpl_exception_raise_named("TypeError","member access on a value that is not an object");return 0;}
  const char *field=swpl_string_lookup(field_id);
  if(!field){swpl_exception_raise_named("AttributeError","invalid field-name string id");return 0;}
  SwplFieldReg*r=swpl_find_field(o,field);
  if(!r){
    /* Method name: return a bound-method callable boxed as `any`, so
     * `var f = a.get; f()` and `a.get()` both dispatch polymorphically
     * through the vtable (code = field_id + 1). */
    for(const SwplClass*k=o->klass;k;k=k->base){
      const SwplVTable*vt=k->vtable;
      if(!vt||!vt->method_names)continue;
      for(size_t i=0;i<vt->method_count;i++)if(vt->method_names[i]&&!strcmp(vt->method_names[i],field)){
        int64_t callable=swpl_callable_new_m((int64_t)(uintptr_t)o,0,field_id+1);
        if(!callable)return 0;
        return swpl_any_box(SWPL_ANY_FUNCTION,callable);
      }
    }
    char message[256];(void)snprintf(message,sizeof(message),"'%s' object has no attribute '%s'",o->klass&&o->klass->name?o->klass->name:"<unknown>",field);
    swpl_exception_raise_named("AttributeError",message);return 0;
  }
  int64_t raw=swpl_object_field_get(o,r->offset);
  if(swpl_exception_pending())return 0;
  if(r->tag==0)return raw; /* any-typed field: payload is already boxed */
  return swpl_any_box(r->tag,raw);
}
int64_t swpl_any_member_set(int64_t receiver,int64_t field_id,int64_t value){
  SwplObject*o=swpl_any_as_object(receiver);
  if(!o){if(!swpl_exception_pending())swpl_exception_raise_named("TypeError","member assignment on a value that is not an object");return 0;}
  const char *field=swpl_string_lookup(field_id);
  if(!field){swpl_exception_raise_named("AttributeError","invalid field-name string id");return 0;}
  SwplFieldReg*r=swpl_find_field(o,field);
  if(!r){
    char message[256];(void)snprintf(message,sizeof(message),"'%s' object has no attribute '%s'",o->klass&&o->klass->name?o->klass->name:"<unknown>",field);
    swpl_exception_raise_named("AttributeError",message);return 0;
  }
  int64_t raw=value;
  if(r->tag!=0){
    SwplAnyValue*v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
    if(v)raw=swpl_any_unbox(value,r->tag);
  }
  if(swpl_exception_pending())return 0;
  swpl_object_field_set(o,r->offset,raw);
  return value;
}
int64_t swpl_any_payload(int64_t value){
  SwplAnyValue*v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  return v?v->payload:value;
}
/* Method/function return-tag registries let dynamic calls box their
 * raw result correctly. Tag 10 is the sentinel for "declared -> any"
 * (the thunk already returned a boxed pointer); tag 0 is unknown. */
typedef struct SwplMethodTag { char *class_name,*method_name; int64_t tag; struct SwplMethodTag *next; } SwplMethodTag;
static SwplMethodTag *swpl_method_tags;
void swpl_method_return_register(const char *class_name,const char *method_name,int64_t tag){
  if(!class_name||!method_name)return;
  for(SwplMethodTag*r=swpl_method_tags;r;r=r->next)if(!strcmp(r->class_name,class_name)&&!strcmp(r->method_name,method_name))return;
  SwplMethodTag*r=(SwplMethodTag*)calloc(1,sizeof(*r));if(!r)return;
  r->class_name=swpl_dup_cstr(class_name);r->method_name=swpl_dup_cstr(method_name);
  if(!r->class_name||!r->method_name){free(r->class_name);free(r->method_name);free(r);return;}
  r->tag=tag;r->next=swpl_method_tags;swpl_method_tags=r;
}
static int64_t swpl_find_method_tag(SwplObject*o,const char *method){
  for(const SwplClass*k=o?o->klass:NULL;k;k=k->base){
    if(!k->name)continue;
    for(SwplMethodTag*r=swpl_method_tags;r;r=r->next)if(!strcmp(r->class_name,k->name)&&!strcmp(r->method_name,method))return r->tag;
  }
  return -1;
}
int64_t swpl_box_by_tag(int64_t tag,int64_t raw){
  if(tag==10)return raw;
  if(tag==SWPL_ANY_NONE)return swpl_any_box(SWPL_ANY_NONE,0);
  if(tag<SWPL_ANY_INT||tag>SWPL_ANY_FUNCTION){swpl_exception_raise_named("TypeError","cannot determine the result type of a dynamic call");return 0;}
  return swpl_any_box(tag,raw);
}
int64_t swpl_object_call_id_any(SwplObject *object,int64_t method_name_id,const int64_t *args,size_t argc){
  const char *name=swpl_string_lookup(method_name_id);
  if(!name){swpl_exception_raise_named("AttributeError","invalid method-name string id");return 0;}
  int64_t raw=swpl_object_call(object,name,args,argc);
  if(swpl_exception_pending())return 0;
  return swpl_box_by_tag(swpl_find_method_tag(object,name),raw);
}
typedef struct SwplFnTag { int64_t fn,tag; struct SwplFnTag *next; } SwplFnTag;
static SwplFnTag *swpl_fn_tags;
void swpl_function_return_register(int64_t fn,int64_t tag){
  if(!fn)return;
  for(SwplFnTag*r=swpl_fn_tags;r;r=r->next)if(r->fn==fn)return;
  SwplFnTag*r=(SwplFnTag*)calloc(1,sizeof(*r));if(!r)return;
  r->fn=fn;r->tag=tag;r->next=swpl_fn_tags;swpl_fn_tags=r;
}
int64_t swpl_function_return_tag(int64_t fn){
  for(SwplFnTag*r=swpl_fn_tags;r;r=r->next)if(r->fn==fn)return r->tag;
  return 0;
}
/* Parameter representation masks, the argument-side counterpart of the
 * return-tag registries above. Bit j set means the callee expects
 * argument j in boxed `any` representation (its declared parameter
 * type is `any`); clear means the raw slot representation every
 * concrete parameter type uses. Dynamic dispatch (`callee: any`)
 * cannot know the callee signature statically, so generated code
 * asks the registry for the mask and adapts each argument (box a
 * concrete value, or payload-extract a boxed `any`) before the
 * indirect call. Unknown callees default to mask 0 (raw), matching
 * the pre-registry behaviour. */
typedef struct SwplFnParamMask { int64_t fn,mask; struct SwplFnParamMask *next; } SwplFnParamMask;
static SwplFnParamMask *swpl_fn_param_masks;
void swpl_function_param_register(int64_t fn,int64_t mask){
  if(!fn)return;
  for(SwplFnParamMask*r=swpl_fn_param_masks;r;r=r->next)if(r->fn==fn)return;
  SwplFnParamMask*r=(SwplFnParamMask*)calloc(1,sizeof(*r));if(!r)return;
  r->fn=fn;r->mask=mask;r->next=swpl_fn_param_masks;swpl_fn_param_masks=r;
}
int64_t swpl_function_param_mask(int64_t fn){
  for(SwplFnParamMask*r=swpl_fn_param_masks;r;r=r->next)if(r->fn==fn)return r->mask;
  return 0;
}
typedef struct SwplMethodParamMask { char *class_name,*method_name; int64_t mask; struct SwplMethodParamMask *next; } SwplMethodParamMask;
static SwplMethodParamMask *swpl_method_param_masks;
void swpl_method_param_register(const char *class_name,const char *method_name,int64_t mask){
  if(!class_name||!method_name)return;
  for(SwplMethodParamMask*r=swpl_method_param_masks;r;r=r->next)if(!strcmp(r->class_name,class_name)&&!strcmp(r->method_name,method_name))return;
  SwplMethodParamMask*r=(SwplMethodParamMask*)calloc(1,sizeof(*r));if(!r)return;
  r->class_name=swpl_dup_cstr(class_name);r->method_name=swpl_dup_cstr(method_name);
  if(!r->class_name||!r->method_name){free(r->class_name);free(r->method_name);free(r);return;}
  r->mask=mask;r->next=swpl_method_param_masks;swpl_method_param_masks=r;
}
int64_t swpl_object_method_param_mask(int64_t receiver,int64_t method_name_id){
  SwplObject*o=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)receiver);
  if(!o)return 0;
  const char *name=swpl_string_lookup(method_name_id);
  if(!name)return 0;
  for(const SwplClass*k=o->klass;k;k=k->base){
    if(!k->name)continue;
    for(SwplMethodParamMask*r=swpl_method_param_masks;r;r=r->next)if(!strcmp(r->class_name,k->name)&&!strcmp(r->method_name,name))return r->mask;
  }
  return 0;
}
int swpl_exception_report(void){
  if(swpl_current_exception_type<0)return 0;
  const char *type=swpl_string_lookup(swpl_current_exception_type);
  const char *message=swpl_string_lookup(swpl_current_exception_message);
  fprintf(stderr,"Uncaught SWPL exception%s%s%s%s\n",type?": ":"",type?type:"",message?": ":"",message?message:"");
  return 1;
}
/* Interned strings live for the whole process (ids stay valid until
 * shutdown), so freshly interned copies come from bump-allocated arena
 * blocks instead of one malloc per string. Sequential placement also
 * keeps strings created together cache-local for later probes. Large
 * strings fall back to malloc and are freed individually (owns=1);
 * arena strings has owns=0 and blocks are freed wholesale at shutdown. */
typedef struct SwplStringBlock { struct SwplStringBlock *next; char data[(size_t)1<<20]; } SwplStringBlock;
static SwplStringBlock *swpl_string_blocks; static char *swpl_string_block_cur,*swpl_string_block_end;
static char *swpl_arena_alloc(size_t n,unsigned char *owned){
  *owned=0;
  if(n>(size_t)1<<20){char *p=(char*)malloc(n);if(p)*owned=1;return p;}
  if(!swpl_string_block_cur||(size_t)(swpl_string_block_end-swpl_string_block_cur)<n){
    SwplStringBlock *b=(SwplStringBlock*)malloc(sizeof(*b));if(!b)return NULL;
    b->next=swpl_string_blocks;swpl_string_blocks=b;
    swpl_string_block_cur=b->data;swpl_string_block_end=b->data+sizeof(b->data);
  }
  char *p=swpl_string_block_cur;swpl_string_block_cur+=n;return p;
}
/* Register an already-probed empty slot. Nothing between probe and
 * register interns another string, so the slot stays valid. */
static int64_t swpl_intern_register(char *value,uint64_t h,size_t length,unsigned char owns,SwplInternSlot *slot){
  if(next_string_id>INT32_MAX){if(owns)free(value);swpl_exception_raise_named("OverflowError","string identifier space exhausted");return -1;}
  if(!swpl_shutdown_registered)swpl_register_shutdown();
  int64_t id=next_string_id++;
  /* StringEntry records exist only so shutdown can free malloc-owned
   * buffers; arena copies (owns=0) need none -- the by-id index above
   * the fallback walk already resolves every registered id. */
  if(owns){
    StringEntry*e=swpl_string_entry_new();if(!e){free(value);swpl_exception_raise_named("MemoryError","unable to register owned string");return -1;}
    e->id=id;e->value=value;e->hash=h;e->owns_value=1;e->next=strings;strings=e;
  }
  swpl_string_index_set_len(id,value,length);swpl_string_cache_hash(id,value,h);
  if(slot){slot->hash=(uint32_t)(h>>32);slot->value=value;slot->id=(int32_t)id;string_hash_count++;}
  return id;
}
static int64_t swpl_string_store_owned_len(char *value,size_t length){
  if(!value)return -1;
  /* The hash is needed only to probe the intern table. Past the limit
   * stores append without probing, so skip hashing entirely and let
   * the by-id hash cache stay 0 ("unknown") until map hashing computes
   * it on first use -- this also skips hashing huge join/read buffers. */
  uint64_t h=0;
  SwplInternSlot *slot=NULL;
  if(string_hash_count<SWPL_INTERN_LIMIT){
    h=swpl_string_hash_of_len(value,length);
    slot=swpl_intern_find_or_free_slot(value,h,length);
    if(!slot){free(value);swpl_exception_raise_named("MemoryError","unable to grow string intern table");return -1;}
    if(slot->value){int64_t existing=slot->id;free(value);return existing;}
  }
  return swpl_intern_register(value,h,length,1,slot);
}
/* Intern a string that lives in somebody else's buffer (concat result
 * on the stack, a slice of a larger string, a JSON token): duplicates
 * cost no allocation at all, misses copy once into the arena. */
static int64_t swpl_string_store_borrowed_len(const char *value,size_t length){
  if(!value)return -1;
  uint64_t h=0; /* lazy when appending past the intern limit (see owned store) */
  SwplInternSlot *slot=NULL;
  if(string_hash_count<SWPL_INTERN_LIMIT){
    h=swpl_string_hash_of_len(value,length);
    slot=swpl_intern_find_or_free_slot(value,h,length);
    if(!slot){swpl_exception_raise_named("MemoryError","unable to grow string intern table");return -1;}
    if(slot->value)return slot->id;
  }
  unsigned char owns=0;char *copy=swpl_arena_alloc(length+1,&owns);
  if(!copy){swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}
  memcpy(copy,value,length);copy[length]='\0';
  return swpl_intern_register(copy,h,length,owns,slot);
}
static int64_t swpl_string_store_owned(char *value){if(!value)return -1;return swpl_string_store_owned_len(value,strlen(value));}
void swpl_exception_raise_named(const char *type,const char *message){
  if(swpl_current_exception_type>=0)return;
  char *tcopy=NULL,*mcopy=NULL;
  if(type){size_t n=strlen(type);tcopy=(char*)malloc(n+1);if(tcopy)memcpy(tcopy,type,n+1);}
  if(message){size_t n=strlen(message);mcopy=(char*)malloc(n+1);if(mcopy)memcpy(mcopy,message,n+1);}
  int64_t tid=swpl_string_store_owned(tcopy),mid=swpl_string_store_owned(mcopy);
  swpl_exception_raise(tid,mid);
}
static void swpl_coro_shutdown(void);
static void swpl_runtime_shutdown(void){
  swpl_http_curl_shutdown();
  swpl_coro_shutdown();
  while(registered_classes){SwplRegisteredClass*r=registered_classes;registered_classes=r->next;if(r->method_names)for(size_t i=0;i<r->vtable.method_count;i++)free(r->method_names[i]);free(r->method_names);free(r->methods);free(r->pointer_offsets);free(r->name);free(r);}
  while(swpl_lists){SwplNativeList*n=swpl_lists->next;free(swpl_lists->items);swpl_lists=n;}
  while(swpl_maps){SwplNativeMap*n=swpl_maps->next;free(swpl_maps->entries);swpl_maps=n;}
  while(swpl_files){SwplFileHandle*n=swpl_files->next;if(swpl_files->stream)fclose(swpl_files->stream);free(swpl_files);swpl_files=n;}
  while(swpl_ws_handles){SwplWsHandle*n=swpl_ws_handles->next;free(swpl_ws_handles->inbuf);free(swpl_ws_handles->msg);free(swpl_ws_handles->frag);free(swpl_ws_handles);swpl_ws_handles=n;}
  while(swpl_http_pool){SwplHttpPoolEntry*n=swpl_http_pool->next;free(swpl_http_pool->ca_file);free(swpl_http_pool);swpl_http_pool=n;}
  while(swpl_tcp_handles){
    SwplTcpHandle*n=swpl_tcp_handles->next;
    free(swpl_tcp_handles->http_leftover);
#if defined(SWPL_WITH_OPENSSL)
    if(swpl_tcp_handles->tls_session){SSL_shutdown(swpl_tcp_handles->tls_session);SSL_free(swpl_tcp_handles->tls_session);}
    if(swpl_tcp_handles->tls_context)SSL_CTX_free(swpl_tcp_handles->tls_context);
#endif
    if(swpl_tcp_handles->socket!=SWPL_INVALID_SOCKET){
#if defined(_WIN32)
closesocket(swpl_tcp_handles->socket);
#else
close(swpl_tcp_handles->socket);
#endif
    }
    free(swpl_tcp_handles);swpl_tcp_handles=n;
  }
#if defined(_WIN32)
if(swpl_winsock_started)WSACleanup();
#endif
  free(string_hash);string_hash=NULL;string_hash_cap=string_hash_count=0;
  free(string_hash_by_id);string_hash_by_id=NULL;string_hash_by_id_cap=0;
  while(swpl_string_blocks){SwplStringBlock*n=swpl_string_blocks->next;free(swpl_string_blocks);swpl_string_blocks=n;}swpl_string_block_cur=swpl_string_block_end=NULL;
  while(swpl_any_blocks){SwplAnyBlock*n=swpl_any_blocks->next;free(swpl_any_blocks);swpl_any_blocks=n;}swpl_any_block_cur=NULL;
  swpl_list_free_all();swpl_map_free_all();
  while(strings){StringEntry*n=strings->next;if(strings->owns_value)free((void*)strings->value);strings=n;}
  while(swpl_string_entry_blocks){SwplStringEntryBlock*b=swpl_string_entry_blocks->next;free(swpl_string_entry_blocks);swpl_string_entry_blocks=b;}swpl_string_entry_block_used=0;
  while(heap_head){SwplObject*n=heap_head->next;free(heap_head);heap_head=n;}
  free(global_values);free(global_initialized);global_values=NULL;global_initialized=NULL;global_count=0;global_storage_initialized=0;live_count=0;allocated_bytes=0;
}
int64_t swpl_read_text_id(int64_t path_id){const char*path=swpl_string_lookup(path_id);if(!path)return -1;FILE*f=fopen(path,"rb");if(!f)return -1;if(fseek(f,0,SEEK_END)!=0){fclose(f);return -1;}long end=ftell(f);if(end<0||fseek(f,0,SEEK_SET)!=0){fclose(f);return -1;}size_t size=(size_t)end;char*buf=(char*)malloc(size+1);if(!buf){fclose(f);return -1;}size_t got=fread(buf,1,size,f);int failed=ferror(f);fclose(f);if(failed||got!=size){free(buf);return -1;}buf[size]='\0';return swpl_string_store_owned_len(buf,size);}
static int64_t swpl_write_mode(int64_t path_id,int64_t text_id,const char*mode){const char*path=swpl_string_lookup(path_id);const char*text=swpl_string_lookup(text_id);if(!path||!text)return 0;FILE*f=fopen(path,mode);if(!f)return 0;size_t n=strlen(text);size_t written=fwrite(text,1,n,f);int close_status=fclose(f);return written==n&&close_status==0?1:0;}
int64_t swpl_write_text_ids(int64_t p,int64_t t){return swpl_write_mode(p,t,"wb");}
/* Binary-safe file I/O: bytes are carried as List<int> values 0..255, so
   arbitrary files (images, PDFs, archives) round-trip 1:1 including NUL
   bytes -- unlike the text path, which is UTF-8 validated. */
void *swpl_file_read_bytes_ids(int64_t path_id){
  const char *path=swpl_string_lookup(path_id);
  void *list=swpl_list_new();
  if(!list)return NULL;
  if(!path){swpl_exception_raise_named("ValueError","read_bytes expects a valid path string");return list;}
  FILE *f=fopen(path,"rb");
  if(!f){swpl_exception_raise_named("OSError","unable to open file for binary read");return list;}
  unsigned char chunk[8192];
  size_t got;
  while((got=fread(chunk,1,sizeof(chunk),f))>0){
    for(size_t i=0;i<got;i++){
      swpl_list_push(list,(int64_t)chunk[i]);
      if(swpl_exception_pending()){fclose(f);return list;}
    }
  }
  int failed=ferror(f);
  fclose(f);
  if(failed){swpl_exception_raise_named("OSError","binary file read failed");}
  return list;
}
int64_t swpl_file_write_bytes_ids(int64_t path_id,void *data){
  const char *path=swpl_string_lookup(path_id);
  SwplNativeList *bytes=swpl_find_native_list(data);
  if(!path){swpl_exception_raise_named("ValueError","write_bytes expects a valid path string");return 0;}
  if(!bytes){swpl_exception_raise_named("TypeError","write_bytes expects a native byte list");return 0;}
  /* Validate everything BEFORE opening, so a bad value can never truncate
     an existing file. */
  for(size_t i=0;i<bytes->len;i++){
    int64_t value=bytes->items[i];
    if(value<0||value>255){swpl_exception_raise_named("ValueError","byte values must be in 0..255");return 0;}
  }
  FILE *f=fopen(path,"wb");
  if(!f){swpl_exception_raise_named("OSError","unable to open file for binary write");return 0;}
  int ok=1;
  for(size_t i=0;i<bytes->len;i++){
    if(fputc((int)bytes->items[i],f)==EOF){ok=0;break;}
  }
  if(fclose(f)!=0)ok=0;
  if(!ok){swpl_exception_raise_named("OSError","binary file write failed");return 0;}
  return 1;
}
int64_t swpl_append_text_ids(int64_t p,int64_t t){return swpl_write_mode(p,t,"ab");}
int64_t swpl_file_exists_id(int64_t path_id){const char*path=swpl_string_lookup(path_id);if(!path)return 0;FILE*f=fopen(path,"rb");if(!f)return 0;fclose(f);return 1;}
int64_t swpl_remove_file_id(int64_t path_id){const char*path=swpl_string_lookup(path_id);return path&&remove(path)==0?1:0;}
int64_t swpl_file_size_id(int64_t path_id){const char*path=swpl_string_lookup(path_id);if(!path)return -1;struct stat st;if(stat(path,&st)!=0||!S_ISREG(st.st_mode)||st.st_size<0)return -1;return (int64_t)st.st_size;}
int64_t swpl_is_dir_id(int64_t path_id){const char*path=swpl_string_lookup(path_id);if(!path)return 0;struct stat st;return stat(path,&st)==0&&S_ISDIR(st.st_mode)?1:0;}
int64_t swpl_copy_file_ids(int64_t source_id,int64_t target_id){const char*source=swpl_string_lookup(source_id),*target=swpl_string_lookup(target_id);if(!source||!target||strcmp(source,target)==0)return 0;FILE*in=fopen(source,"rb");if(!in)return 0;FILE*out=fopen(target,"wb");if(!out){fclose(in);return 0;}unsigned char buffer[16384];int ok=1;for(;;){size_t n=fread(buffer,1,sizeof(buffer),in);if(n&&fwrite(buffer,1,n,out)!=n){ok=0;break;}if(n<sizeof(buffer)){if(ferror(in))ok=0;break;}}if(fclose(in)!=0)ok=0;if(fclose(out)!=0)ok=0;if(!ok)remove(target);return ok?1:0;}
int64_t swpl_env_get_id(int64_t name_id){const char*name=swpl_string_lookup(name_id);if(!name)return -1;const char*value=getenv(name);if(!value)return -1;size_t n=strlen(value);char*copy=(char*)malloc(n+1);if(!copy)return -1;memcpy(copy,value,n+1);return swpl_string_store_owned(copy);}
int64_t swpl_env_set_ids(int64_t name_id,int64_t value_id){const char*name=swpl_string_lookup(name_id);const char*value=swpl_string_lookup(value_id);if(!name||!value||strchr(name,'='))return 0;
#if defined(_WIN32)
  return _putenv_s(name,value)==0?1:0;
#else
  return setenv(name,value,1)==0?1:0;
#endif
}
int64_t swpl_env_exists_id(int64_t name_id){const char*name=swpl_string_lookup(name_id);return name&&getenv(name)!=NULL?1:0;}
int64_t swpl_env_unset_id(int64_t name_id){const char*name=swpl_string_lookup(name_id);if(!name||strchr(name,'='))return 0;
#if defined(_WIN32)
  return _putenv_s(name,"")==0?1:0;
#else
  return unsetenv(name)==0?1:0;
#endif
}
/* Process execution. Exit codes are normalized to the plain exit status
 * (128+signal when killed by a signal on POSIX; -1 when the spawn itself
 * failed), matching Python subprocess returncodes on POSIX. */
static int64_t swpl_last_popen_exit=-1;
static int64_t swpl_normalize_exit_status(int status){
  if(status==-1)return -1;
#if defined(_WIN32)
  return (int64_t)status;
#else
  if(WIFEXITED(status))return (int64_t)WEXITSTATUS(status);
  if(WIFSIGNALED(status))return 128+(int64_t)WTERMSIG(status);
  return -1;
#endif
}
int64_t swpl_os_system_id(int64_t command_id){const char*command=swpl_string_lookup(command_id);if(!command)return -1;fflush(stdout);int status=system(command);return swpl_normalize_exit_status(status);}
#if defined(_WIN32)
#define SWPL_POPEN _popen
#define SWPL_PCLOSE _pclose
#else
#define SWPL_POPEN popen
#define SWPL_PCLOSE pclose
#endif
int64_t swpl_os_popen_id(int64_t command_id){
  const char*command=swpl_string_lookup(command_id);
  swpl_last_popen_exit=-1;
  if(!command)return -1;
  fflush(stdout);
  FILE*f=SWPL_POPEN(command,"r");
  if(!f)return -1;
  size_t cap=8192,len=0;char*buf=(char*)malloc(cap);
  if(!buf){SWPL_PCLOSE(f);return -1;}
  for(;;){
    if(len+4096+1>cap){size_t nc=cap*2;char*nb=(char*)realloc(buf,nc);if(!nb){free(buf);SWPL_PCLOSE(f);return -1;}buf=nb;cap=nc;}
    size_t got=fread(buf+len,1,4096,f);len+=got;
    if(got<4096)break;
  }
  int status=SWPL_PCLOSE(f);
  swpl_last_popen_exit=swpl_normalize_exit_status(status);
  buf[len]='\0';
  return swpl_string_store_owned(buf);
}
int64_t swpl_os_popen_exit(void){return swpl_last_popen_exit;}

/* ---- Generic FFI support -------------------------------------------------
   `extern fn` declarations marshal scalars at the C boundary (see the
   wrappers codegen generates); these helpers cover the two things C
   cannot do itself: SWPL string id <-> const char*, and opaque
   cells/buffers for out-parameters and native-owned handles. Pointer
   values are SWPL `ptr` = the raw address in an i64 slot (0 == NULL).
   Lifetime rule: ffi_alloc_* memory is caller-owned -- release it with
   ffi_free once the native side is done with it. */
const char *swpl_ffi_cstr(int64_t id){
  const char *value=swpl_string_lookup(id);
  if(!value){swpl_exception_raise_named("ValueError","invalid string identifier in FFI call");return "";}
  return value;
}
int64_t swpl_ffi_intern(const char *value){
  if(!value)return -1;
  return swpl_string_store_borrowed_len(value,strlen(value));
}
int64_t swpl_ffi_null(void){return 0;}
int64_t swpl_ffi_cast(int64_t value){return value;}
static void *swpl_ffi_require(int64_t ptr,const char *what){
  if(!ptr){swpl_exception_raise_named("ValueError",what);return NULL;}
  return (void *)(uintptr_t)(uint64_t)ptr;
}
int64_t swpl_ffi_alloc_int(int64_t value){
  int64_t *cell=(int64_t *)malloc(sizeof(int64_t));
  if(!cell){swpl_exception_raise_named("MemoryError","unable to allocate FFI int cell");return 0;}
  *cell=value;
  return (int64_t)(uintptr_t)cell;
}
int64_t swpl_ffi_alloc_ptr(int64_t value){
  void **cell=(void **)malloc(sizeof(void *));
  if(!cell){swpl_exception_raise_named("MemoryError","unable to allocate FFI pointer cell");return 0;}
  *cell=(void *)(uintptr_t)(uint64_t)value;
  return (int64_t)(uintptr_t)cell;
}
int64_t swpl_ffi_alloc_bytes(int64_t count){
  if(count<0){swpl_exception_raise_named("ValueError","ffi_alloc_bytes expects a non-negative size");return 0;}
  void *buffer=calloc((size_t)(count?count:1),1);
  if(!buffer){swpl_exception_raise_named("MemoryError","unable to allocate FFI byte buffer");return 0;}
  return (int64_t)(uintptr_t)buffer;
}
void swpl_ffi_free(int64_t ptr){free((void *)(uintptr_t)(uint64_t)ptr);}
int64_t swpl_ffi_load_int(int64_t ptr){
  void *cell=swpl_ffi_require(ptr,"ffi_load_int expects a non-null pointer");
  return cell?*(int64_t *)cell:0;
}
void swpl_ffi_store_int(int64_t ptr,int64_t value){
  void *cell=swpl_ffi_require(ptr,"ffi_store_int expects a non-null pointer");
  if(cell)*(int64_t *)cell=value;
}
int64_t swpl_ffi_load_ptr(int64_t ptr){
  void *cell=swpl_ffi_require(ptr,"ffi_load_ptr expects a non-null pointer");
  return cell?(int64_t)(uintptr_t)(*(void **)cell):0;
}
void swpl_ffi_store_ptr(int64_t ptr,int64_t value){
  void *cell=swpl_ffi_require(ptr,"ffi_store_ptr expects a non-null pointer");
  if(cell)*(void **)cell=(void *)(uintptr_t)(uint64_t)value;
}
int64_t swpl_ffi_read_cstr(int64_t ptr){
  void *cell=swpl_ffi_require(ptr,"ffi_read_cstr expects a non-null pointer");
  if(!cell)return -1;
  return swpl_string_store_borrowed_len((const char *)cell,strlen((const char *)cell));
}
/* The caller owns the buffer size: ffi_alloc_bytes(len(text)+1) first.
   This is the one deliberately unsafe helper -- C has no lengths. */
void swpl_ffi_write_cstr(int64_t ptr,int64_t text_id){
  void *cell=swpl_ffi_require(ptr,"ffi_write_cstr expects a non-null pointer");
  const char *text=swpl_string_lookup(text_id);
  if(!cell)return;
  if(!text){swpl_exception_raise_named("ValueError","ffi_write_cstr expects a valid string");return;}
  strcpy((char *)cell,text);
}

/* ---- Shell-free argv process execution -----------------------------------
   No shell is ever involved: argv[0] is exec'd directly (execvp PATH
   search), so arguments containing spaces, quotes, `;`, `$()` etc. are
   inert data, never parsed. This is the safe counterpart of the legacy
   shell-string os_system/os_popen primitives, which remain only for
   compatibility. */
static char **swpl_argv_from_list(void *list_value){
  SwplNativeList *list=swpl_find_native_list(list_value);
  if(!list){swpl_exception_raise_named("TypeError","process execution expects a List<str> argv");return NULL;}
  if(list->len==0){swpl_exception_raise_named("ValueError","argv must not be empty");return NULL;}
  char **argv=(char **)malloc((list->len+1)*sizeof(char *));
  if(!argv){swpl_exception_raise_named("MemoryError","unable to allocate argv");return NULL;}
  for(size_t i=0;i<list->len;i++){
    const char *entry=swpl_string_lookup(list->items[i]);
    if(!entry){free(argv);swpl_exception_raise_named("TypeError","argv entries must all be strings");return NULL;}
    argv[i]=(char *)entry;
  }
  argv[list->len]=NULL;
  return argv;
}
#if defined(_WIN32)
/* Windows has no fork/execvp. exec goes through the CRT spawn family
   (still no shell); capture quotes each argument for _popen's command
   line, which the CRT then parses back apart. Interactive spawn uses
   CreateProcess with inheritable stdin/stdout pipes, mirroring the
   POSIX fork/execvp version below: the child's stderr is inherited and
   writes to a dead child fail instead of raising an exception. */
int64_t swpl_os_exec_argv(void *list_value){
  char **argv=swpl_argv_from_list(list_value);
  if(!argv)return -1;
  int status=_spawnvp(_P_WAIT,argv[0],(const char *const *)argv);
  free(argv);
  return (int64_t)status;
}
int64_t swpl_os_popen_argv(void *list_value){
  char **argv=swpl_argv_from_list(list_value);
  if(!argv)return -1;
  size_t cap=256,len=0;char *command=(char *)malloc(cap);
  if(!command){free(argv);swpl_exception_raise_named("MemoryError","unable to allocate command line");return -1;}
  for(size_t i=0;argv[i];i++){
    size_t n=strlen(argv[i])*2+4;
    if(len+n+2>cap){while(len+n+2>cap){if(cap>SIZE_MAX/2){free(command);free(argv);swpl_exception_raise_named("OverflowError","command line too large");return -1;}cap*=2;}char *nb=(char *)realloc(command,cap);if(!nb){free(command);free(argv);swpl_exception_raise_named("MemoryError","unable to allocate command line");return -1;}command=nb;}
    if(i)command[len++]=' ';
    command[len++]='"';
    for(const char *p=argv[i];*p;p++){if(*p=='"'||*p=='\\')command[len++]='\\';command[len++]=*p;}
    command[len++]='"';
  }
  command[len]='\0';
  free(argv);
  fflush(stdout);
  FILE *f=SWPL_POPEN(command,"r");
  free(command);
  if(!f){swpl_last_popen_exit=-1;swpl_exception_raise_named("OSError","unable to start process");return -1;}
  size_t cap2=8192,len2=0;char *buf=(char *)malloc(cap2);
  if(!buf){SWPL_PCLOSE(f);return -1;}
  for(;;){if(len2+4096+1>cap2){size_t nc=cap2*2;char *nb=(char *)realloc(buf,nc);if(!nb){free(buf);SWPL_PCLOSE(f);return -1;}buf=nb;cap2=nc;}size_t got=fread(buf+len2,1,4096,f);len2+=got;if(got<4096)break;}
  int status=SWPL_PCLOSE(f);
  swpl_last_popen_exit=swpl_normalize_exit_status(status);
  buf[len2]='\0';
  return swpl_string_store_owned(buf);
}
typedef struct SwplProcess { int64_t id; int64_t pid; HANDLE hprocess; HANDLE hthread; FILE *in,*out; int waited; int64_t status; struct SwplProcess *next; } SwplProcess;
static SwplProcess *swpl_processes; static int64_t swpl_next_process_id=1;
static SwplProcess *swpl_process_lookup(int64_t id){for(SwplProcess*p=swpl_processes;p;p=p->next)if(p->id==id)return p;return NULL;}
static SwplProcess *swpl_process_require(int64_t id){
  SwplProcess *p=swpl_process_lookup(id);
  if(!p)swpl_exception_raise_named("ValueError","invalid process handle");
  return p;
}
static int swpl_cmdline_append(char **buf,size_t *cap,size_t *len,char c){
  if(*len+2>*cap){
    if(*cap>SIZE_MAX/2)return 0;
    size_t nc=*cap*2;char *nb=(char *)realloc(*buf,nc);
    if(!nb)return 0;
    *buf=nb;*cap=nc;
  }
  (*buf)[(*len)++]=c;
  return 1;
}
/* Quote argv for CreateProcess using the standard CRT rules: wrap in
   double quotes, double a run of backslashes that precedes a quote or
   the closing quote, and backslash-escape embedded quotes. */
static char *swpl_windows_command_line(char **argv){
  size_t cap=256,len=0;char *buf=(char *)malloc(cap);
  if(!buf)return NULL;
  for(size_t i=0;argv[i];i++){
    if(i&&!swpl_cmdline_append(&buf,&cap,&len,' ')){free(buf);return NULL;}
    if(!swpl_cmdline_append(&buf,&cap,&len,'"')){free(buf);return NULL;}
    const char *p=argv[i];
    while(*p){
      if(*p=='\\'){
        size_t run=0;while(p[run]=='\\')run++;
        const char *next=p+run;
        size_t emit=(*next=='"'||*next=='\0')?run*2:run;
        for(size_t k=0;k<emit;k++)if(!swpl_cmdline_append(&buf,&cap,&len,'\\')){free(buf);return NULL;}
        p=next;
        continue;
      }
      if(*p=='"'){
        if(!swpl_cmdline_append(&buf,&cap,&len,'\\')||!swpl_cmdline_append(&buf,&cap,&len,'"')){free(buf);return NULL;}
        p++;
        continue;
      }
      if(!swpl_cmdline_append(&buf,&cap,&len,*p)){free(buf);return NULL;}
      p++;
    }
    if(!swpl_cmdline_append(&buf,&cap,&len,'"')){free(buf);return NULL;}
  }
  buf[len]='\0';
  return buf;
}
int64_t swpl_os_spawn_argv(void *list_value){
  char **argv=swpl_argv_from_list(list_value);
  if(!argv)return -1;
  char *cmdline=swpl_windows_command_line(argv);
  if(!cmdline){free(argv);swpl_exception_raise_named("MemoryError","unable to allocate command line");return -1;}
  SECURITY_ATTRIBUTES sa;
  sa.nLength=sizeof(sa);sa.lpSecurityDescriptor=NULL;sa.bInheritHandle=TRUE;
  HANDLE in_read=NULL,in_write=NULL,out_read=NULL,out_write=NULL;
  if(!CreatePipe(&in_read,&in_write,&sa,0)||!CreatePipe(&out_read,&out_write,&sa,0)){
    if(in_read)CloseHandle(in_read);
    if(in_write)CloseHandle(in_write);
    if(out_read)CloseHandle(out_read);
    if(out_write)CloseHandle(out_write);
    free(cmdline);free(argv);
    swpl_exception_raise_named("OSError","unable to create pipes");
    return -1;
  }
  /* Only the child's ends (in_read/out_write) stay inheritable. */
  SetHandleInformation(in_write,HANDLE_FLAG_INHERIT,0);
  SetHandleInformation(out_read,HANDLE_FLAG_INHERIT,0);
  STARTUPINFOA si;ZeroMemory(&si,sizeof(si));
  si.cb=sizeof(si);
  si.dwFlags=STARTF_USESTDHANDLES;
  si.hStdInput=in_read;
  si.hStdOutput=out_write;
  si.hStdError=GetStdHandle(STD_ERROR_HANDLE);
  PROCESS_INFORMATION pi;ZeroMemory(&pi,sizeof(pi));
  fflush(stdout);fflush(stderr);
  BOOL ok=CreateProcessA(NULL,cmdline,NULL,NULL,TRUE,0,NULL,NULL,&si,&pi);
  free(cmdline);free(argv);
  CloseHandle(in_read);CloseHandle(out_write);
  if(!ok){
    CloseHandle(in_write);CloseHandle(out_read);
    swpl_exception_raise_named("OSError","unable to start process");
    return -1;
  }
  SwplProcess *proc=(SwplProcess *)calloc(1,sizeof(SwplProcess));
  if(!proc){
    CloseHandle(in_write);CloseHandle(out_read);
    TerminateProcess(pi.hProcess,1);
    CloseHandle(pi.hProcess);CloseHandle(pi.hThread);
    swpl_exception_raise_named("MemoryError","unable to register process");
    return -1;
  }
  proc->id=swpl_next_process_id++;
  proc->pid=(int64_t)pi.dwProcessId;
  proc->hprocess=pi.hProcess;
  proc->hthread=pi.hThread;
  int in_fd=_open_osfhandle((intptr_t)in_write,_O_TEXT);
  if(in_fd>=0){
    proc->in=_fdopen(in_fd,"w");
    if(!proc->in)_close(in_fd);
  }else{
    CloseHandle(in_write);
  }
  int out_fd=_open_osfhandle((intptr_t)out_read,_O_TEXT);
  if(out_fd>=0){
    proc->out=_fdopen(out_fd,"r");
    if(!proc->out)_close(out_fd);
  }else{
    CloseHandle(out_read);
  }
  if(!proc->in||!proc->out){
    if(proc->in)fclose(proc->in);
    if(proc->out)fclose(proc->out);
    TerminateProcess(pi.hProcess,1);
    CloseHandle(pi.hProcess);CloseHandle(pi.hThread);
    free(proc);
    swpl_exception_raise_named("OSError","unable to open process pipes");
    return -1;
  }
  proc->next=swpl_processes;swpl_processes=proc;
  return proc->id;
}
int64_t swpl_os_process_read_line(int64_t handle){
  SwplProcess *proc=swpl_process_require(handle);
  if(!proc||!proc->out)return swpl_string_store_borrowed_len("",0);
  size_t cap=128,len=0;char *buf=(char *)malloc(cap);
  if(!buf)return swpl_string_store_borrowed_len("",0);
  int c;int any=0;
  while((c=fgetc(proc->out))!=EOF){
    any=1;
    if(c=='\n')break;
    if(len+2>cap){
      if(cap>SIZE_MAX/2){free(buf);return swpl_string_store_borrowed_len("",0);}
      size_t nc=cap*2;char *nb=(char *)realloc(buf,nc);
      if(!nb){free(buf);return swpl_string_store_borrowed_len("",0);}
      buf=nb;cap=nc;
    }
    buf[len++]=(char)c;
  }
  if(!any){free(buf);return swpl_string_store_borrowed_len("",0);}
  if(len&&buf[len-1]=='\r')len--;
  int64_t id=swpl_string_store_borrowed_len(buf,len);
  free(buf);
  return id;
}
int64_t swpl_os_process_write(int64_t handle,int64_t text_id){
  SwplProcess *proc=swpl_process_require(handle);
  const char *text=swpl_string_lookup(text_id);
  if(!proc||!text||!proc->in){if(text&&proc)swpl_exception_raise_named("ValueError","process stdin is closed");return 0;}
  size_t len=swpl_cached_bytelen(text_id,text);
  return fwrite(text,1,len,proc->in)==len&&fflush(proc->in)==0?1:0;
}
int64_t swpl_os_process_wait(int64_t handle){
  SwplProcess *proc=swpl_process_require(handle);
  if(!proc)return -1;
  if(proc->in){fclose(proc->in);proc->in=NULL;}
  if(!proc->waited){
    if(proc->hprocess){
      DWORD code=0;
      if(WaitForSingleObject(proc->hprocess,INFINITE)==WAIT_OBJECT_0&&GetExitCodeProcess(proc->hprocess,&code))proc->status=(int64_t)code;
      else proc->status=-1;
      CloseHandle(proc->hprocess);proc->hprocess=NULL;
    }
    if(proc->hthread){CloseHandle(proc->hthread);proc->hthread=NULL;}
    proc->waited=1;
  }
  return proc->status;
}
int64_t swpl_os_process_kill(int64_t handle){
  SwplProcess *proc=swpl_process_require(handle);
  return proc&&proc->hprocess&&TerminateProcess(proc->hprocess,1)?1:0;
}
#else
typedef struct SwplProcess { int64_t id; pid_t pid; FILE *in,*out; int waited; int64_t status; struct SwplProcess *next; } SwplProcess;
static SwplProcess *swpl_processes; static int64_t swpl_next_process_id=1;
static SwplProcess *swpl_process_lookup(int64_t id){for(SwplProcess*p=swpl_processes;p;p=p->next)if(p->id==id)return p;return NULL;}
static SwplProcess *swpl_process_require(int64_t id){
  SwplProcess *p=swpl_process_lookup(id);
  if(!p)swpl_exception_raise_named("ValueError","invalid process handle");
  return p;
}
static int64_t swpl_wait_pid(pid_t pid){
  int status=0;
  while(waitpid(pid,&status,0)<0){if(errno!=EINTR)return -1;}
  return swpl_normalize_exit_status(status);
}
int64_t swpl_os_exec_argv(void *list_value){
  char **argv=swpl_argv_from_list(list_value);
  if(!argv)return -1;
  fflush(NULL);
  pid_t pid=fork();
  if(pid==0){execvp(argv[0],argv);_exit(127);}
  free(argv);
  if(pid<0){swpl_exception_raise_named("OSError","unable to fork process");return -1;}
  return swpl_wait_pid(pid);
}
int64_t swpl_os_popen_argv(void *list_value){
  char **argv=swpl_argv_from_list(list_value);
  if(!argv)return -1;
  int pipes[2];
  if(pipe(pipes)!=0){free(argv);swpl_exception_raise_named("OSError","unable to create pipe");return -1;}
  fflush(NULL);
  pid_t pid=fork();
  if(pid==0){
    close(pipes[0]);
    if(dup2(pipes[1],STDOUT_FILENO)<0)_exit(127);
    close(pipes[1]);
    execvp(argv[0],argv);
    _exit(127);
  }
  free(argv);
  close(pipes[1]);
  if(pid<0){close(pipes[0]);swpl_exception_raise_named("OSError","unable to fork process");swpl_last_popen_exit=-1;return -1;}
  size_t cap=8192,len=0;char *buf=(char *)malloc(cap);
  if(!buf){close(pipes[0]);(void)swpl_wait_pid(pid);swpl_last_popen_exit=-1;return -1;}
  for(;;){
    if(len+4096+1>cap){size_t nc=cap*2;char *nb=(char *)realloc(buf,nc);if(!nb){free(buf);close(pipes[0]);(void)swpl_wait_pid(pid);return -1;}buf=nb;cap=nc;}
    ssize_t got=read(pipes[0],buf+len,4096);
    if(got<0){if(errno==EINTR)continue;break;}
    if(got==0)break;
    len+=(size_t)got;
  }
  close(pipes[0]);
  swpl_last_popen_exit=swpl_wait_pid(pid);
  buf[len]='\0';
  return swpl_string_store_owned(buf);
}
/* Spawned child: stdin/stdout are pipes owned by the returned handle,
   stderr is inherited. SIGPIPE is ignored process-wide once (a dead
   child must turn writes into errors, not kill this process). */
static int swpl_sigpipe_ignored;
int64_t swpl_os_spawn_argv(void *list_value){
  char **argv=swpl_argv_from_list(list_value);
  if(!argv)return -1;
  int inpipe[2],outpipe[2];
  if(pipe(inpipe)!=0||pipe(outpipe)!=0){free(argv);swpl_exception_raise_named("OSError","unable to create pipes");return -1;}
  if(!swpl_sigpipe_ignored){signal(SIGPIPE,SIG_IGN);swpl_sigpipe_ignored=1;}
  fflush(NULL);
  pid_t pid=fork();
  if(pid==0){
    if(dup2(inpipe[0],STDIN_FILENO)<0||dup2(outpipe[1],STDOUT_FILENO)<0)_exit(127);
    close(inpipe[0]);close(inpipe[1]);close(outpipe[0]);close(outpipe[1]);
    execvp(argv[0],argv);
    _exit(127);
  }
  free(argv);
  close(inpipe[0]);close(outpipe[1]);
  if(pid<0){close(inpipe[1]);close(outpipe[0]);swpl_exception_raise_named("OSError","unable to fork process");return -1;}
  SwplProcess *proc=(SwplProcess *)calloc(1,sizeof(SwplProcess));
  if(!proc){close(inpipe[1]);close(outpipe[0]);swpl_exception_raise_named("MemoryError","unable to register process");return -1;}
  proc->id=swpl_next_process_id++;
  proc->pid=pid;
  proc->in=fdopen(inpipe[1],"w");
  proc->out=fdopen(outpipe[0],"r");
  if(!proc->in||!proc->out){kill(pid,SIGKILL);free(proc);swpl_exception_raise_named("OSError","unable to open process pipes");return -1;}
  proc->next=swpl_processes;swpl_processes=proc;
  return proc->id;
}
int64_t swpl_os_process_read_line(int64_t handle){
  SwplProcess *proc=swpl_process_require(handle);
  if(!proc)return swpl_string_store_borrowed_len("",0);
  char *line=NULL;size_t cap=0;
  ssize_t got=getline(&line,&cap,proc->out);
  if(got<0){free(line);return swpl_string_store_borrowed_len("",0);}
  size_t len=(size_t)got;
  if(len&&line[len-1]=='\n')len--;
  if(len&&line[len-1]=='\r')len--;
  int64_t id=swpl_string_store_borrowed_len(line,len);
  free(line);
  return id;
}
int64_t swpl_os_process_write(int64_t handle,int64_t text_id){
  SwplProcess *proc=swpl_process_require(handle);
  const char *text=swpl_string_lookup(text_id);
  if(!proc||!text||!proc->in){if(text&&proc)swpl_exception_raise_named("ValueError","process stdin is closed");return 0;}
  size_t len=swpl_cached_bytelen(text_id,text);
  return fwrite(text,1,len,proc->in)==len&&fflush(proc->in)==0?1:0;
}
int64_t swpl_os_process_wait(int64_t handle){
  SwplProcess *proc=swpl_process_require(handle);
  if(!proc)return -1;
  if(proc->in){fclose(proc->in);proc->in=NULL;}
  if(!proc->waited){proc->status=swpl_wait_pid(proc->pid);proc->waited=1;}
  return proc->status;
}
int64_t swpl_os_process_kill(int64_t handle){
  SwplProcess *proc=swpl_process_require(handle);
  return proc&&kill(proc->pid,SIGTERM)==0?1:0;
}
#endif

/* Python print(float) uses repr(float): shortest round-trip decimal. */
void swpl_print_f64(double x){int64_t id=swpl_float_to_str_id(x);const char*s=id>=0?swpl_string_lookup(id):NULL;if(s){puts(s);return;}printf("%.15g\n",x);} double swpl_abs_f64(double x){return fabs(x);} double swpl_min_f64(double a,double b){return a<b?a:b;} double swpl_max_f64(double a,double b){return a>b?a:b;}
double swpl_sqrt_f64(double x){return sqrt(x);} int64_t swpl_floor_i64_from_f64(double x){return (int64_t)floor(x);} int64_t swpl_ceil_i64_from_f64(double x){return (int64_t)ceil(x);}


/* Portable OS/time primitives. All returned strings are runtime-owned string IDs. */
int64_t swpl_os_getcwd_id(void){
#if defined(_WIN32)
  char *p=_getcwd(NULL,0);
#else
  size_t cap=256;char *p=NULL;for(;;){char *n=(char*)realloc(p,cap);if(!n){free(p);return -1;}p=n;if(getcwd(p,cap))break;if(errno!=ERANGE){free(p);return -1;}if(cap>SIZE_MAX/2){free(p);return -1;}cap*=2;}
#endif
  return p?swpl_string_store_owned(p):-1;
}
int64_t swpl_os_getpid(void){
#if defined(_WIN32)
  return (int64_t)_getpid();
#else
  return (int64_t)getpid();
#endif
}
int64_t swpl_os_mkdir_id(int64_t path_id){const char*p=swpl_string_lookup(path_id);if(!p)return 0;
#if defined(_WIN32)
  return _mkdir(p)==0?1:0;
#else
  return mkdir(p,0777)==0?1:0;
#endif
}
int64_t swpl_os_rename_ids(int64_t old_id,int64_t new_id){const char*a=swpl_string_lookup(old_id),*b=swpl_string_lookup(new_id);return a&&b&&rename(a,b)==0?1:0;}
int64_t swpl_os_chdir_id(int64_t path_id){const char*p=swpl_string_lookup(path_id);if(!p)return 0;
#if defined(_WIN32)
 return _chdir(p)==0?1:0;
#else
 return chdir(p)==0?1:0;
#endif
}
int64_t swpl_os_rmdir_id(int64_t path_id){const char*p=swpl_string_lookup(path_id);if(!p)return 0;
#if defined(_WIN32)
 return _rmdir(p)==0?1:0;
#else
 return rmdir(p)==0?1:0;
#endif
}
static int64_t swpl_time_ns_from_total(long double total){
  long double minimum=(long double)INT64_MIN;
  long double maximum_exclusive=-minimum;
  if(total>=maximum_exclusive||total<minimum){
    swpl_exception_raise_named("OverflowError","clock value does not fit in signed nanoseconds");
    return -1;
  }
  return (int64_t)total;
}
static int64_t swpl_time_to_ns(long double seconds,long double nanoseconds){
  if(nanoseconds<0.0L||nanoseconds>=1000000000.0L){
    swpl_exception_raise_named("RuntimeError","clock returned invalid nanoseconds");
    return -1;
  }
  return swpl_time_ns_from_total(seconds*1000000000.0L+nanoseconds);
}
int64_t swpl_time_unix_ns(void){
#if defined(_WIN32)
  FILETIME ft;ULARGE_INTEGER u;GetSystemTimeAsFileTime(&ft);u.LowPart=ft.dwLowDateTime;u.HighPart=ft.dwHighDateTime;return swpl_time_ns_from_total(((long double)u.QuadPart-116444736000000000.0L)*100.0L);
#else
  struct timespec ts;if(clock_gettime(CLOCK_REALTIME,&ts)!=0){swpl_exception_raise_named("OSError","unable to read wall clock");return -1;}return swpl_time_to_ns((long double)ts.tv_sec,(long double)ts.tv_nsec);
#endif
}
int64_t swpl_time_monotonic_ns(void){
#if defined(_WIN32)
  LARGE_INTEGER c,f;if(!QueryPerformanceCounter(&c)||!QueryPerformanceFrequency(&f)||f.QuadPart<=0){swpl_exception_raise_named("OSError","unable to read monotonic clock");return -1;}long double total=(long double)c.QuadPart*1000000000.0L/(long double)f.QuadPart;return swpl_time_ns_from_total(total);
#else
  struct timespec ts;if(clock_gettime(CLOCK_MONOTONIC,&ts)!=0){swpl_exception_raise_named("OSError","unable to read monotonic clock");return -1;}return swpl_time_to_ns((long double)ts.tv_sec,(long double)ts.tv_nsec);
#endif
}
/* ---- Stackful cooperative coroutines (async fn / await) ----
 * Single-threaded (cooperative). Each coroutine runs on its own stack
 * (ucontext on POSIX, fibers on Windows, a parked pthread on Apple
 * platforms where ucontext is deprecated/unavailable).
 * `swpl_coro_await` drives the
 * target to completion; nested awaits compose because every drive saves
 * the resumer's context inside the callee before swapping. `sleep`
 * inside a coroutine suspends it until its wake deadline; the driving
 * loop waits (in the resumer's context) until that deadline passes. */
typedef void (*SwplCoroEntry)(int64_t coro_id);
typedef struct SwplCoro {
  int64_t id;
  SwplCoroEntry entry;
  int64_t *args;
  int64_t nargs;
  int64_t result;
  int64_t err_type;
  int64_t err_msg;
  int state; /* 0 new, 1 suspended/running, 2 done */
  int started;
  int64_t wake_ns;
  void *stack;
  /* POSIX stacks are mmap'd with one PROT_NONE guard page at the low end
   * (stacks grow down): stack_map/stack_map_len describe the whole mapping
   * (guard page + usable stack), or are NULL/0 when malloc fell back. */
  void *stack_map;
  size_t stack_map_len;
  size_t stack_usable;
#if defined(_WIN32)
  void *fiber;
  void *caller_fiber;
#elif defined(SWPL_CORO_PTHREAD)
  pthread_t thread;
  pthread_mutex_t mutex;
  pthread_cond_t cond;
  int thread_created;
  int thread_joined;
  int sync_ready;
  int resume_flag; /* driver -> coroutine: you may run */
  int yield_flag;  /* coroutine -> driver: I yielded/finished */
#else
  ucontext_t ctx;
  ucontext_t caller_ctx;
#endif
} SwplCoro;
static SwplCoro **swpl_coros;
static size_t swpl_coro_count;
static size_t swpl_coro_cap;
static SWPL_THREAD_LOCAL SwplCoro *swpl_current_coro;
#if !defined(SWPL_CORO_PTHREAD)
static SWPL_THREAD_LOCAL SwplCoro *swpl_starting_coro;
#endif
static SwplCoro *swpl_coro_lookup(int64_t id){
  if(id<=0||(uint64_t)id>swpl_coro_count)return NULL;
  return swpl_coros[id-1];
}
/* GC roots: a spawned coroutine's argument words live in C malloc'd storage
 * (`SwplCoro.args`), outside every generated root frame. Without tracing
 * them here, a collection between spawn and `await` sweeps heap arguments
 * (lists/maps/objects) that the coroutine body still reads. Finished
 * coroutines keep their result reachable so a repeated `await` of the same
 * handle stays valid; their arguments are released for collection. */
/* Release a finished coroutine's stack (8 MiB). Only the driver calls this,
 * after the swap back to the resumer's context, never from inside the
 * coroutine itself. The small SwplCoro record and its argument words stay
 * allocated (until shutdown) so a repeated `await` of the same handle still
 * returns the cached result and GC can trace that result; the stack itself
 * is never resumed once state==2. Idempotent. */
static void swpl_coro_release_stack(SwplCoro *c){
  if(!c)return;
#if defined(_WIN32)
  if(c->fiber){DeleteFiber(c->fiber);c->fiber=NULL;}
#elif defined(SWPL_CORO_PTHREAD)
  if(c->thread_created&&!c->thread_joined){
    c->thread_joined=1;
    if(c->state==2){
      /* Finished: the thread signalled the driver and exited (see
       * swpl_coro_switch_to_caller), so joining cannot deadlock and
       * releases its stack. */
      pthread_join(c->thread,NULL);
      if(c->sync_ready){
        pthread_mutex_destroy(&c->mutex);
        pthread_cond_destroy(&c->cond);
        c->sync_ready=0;
      }
    }else{
      /* Suspended at shutdown: detach and deliberately leak the sync
       * objects the parked thread still waits on; the process is exiting. */
      pthread_detach(c->thread);
    }
  }else if(c->sync_ready&&!c->thread_created){
    pthread_mutex_destroy(&c->mutex);
    pthread_cond_destroy(&c->cond);
    c->sync_ready=0;
  }
  c->stack=NULL;c->stack_usable=0;
#else
  if(c->stack_map){munmap(c->stack_map,c->stack_map_len);c->stack_map=NULL;c->stack_map_len=0;}
  else if(c->stack){free(c->stack);}
  c->stack=NULL;c->stack_usable=0;
#endif
}
static void swpl_coro_shutdown(void){
  for(size_t i=0;i<swpl_coro_count;i++){
    SwplCoro *c=swpl_coros[i];if(!c)continue;
    swpl_coro_release_stack(c);
    free(c->args);
    free(c);
    swpl_coros[i]=NULL;
  }
  free(swpl_coros);swpl_coros=NULL;swpl_coro_count=0;swpl_coro_cap=0;
}
static int swpl_trace_coroutine_roots(SwplObject **work,size_t capacity,size_t *used){
  for(size_t i=0;i<swpl_coro_count;i++){
    SwplCoro *c=swpl_coros[i];
    if(!c)continue;
    if(c->state!=2&&c->args){
      for(int64_t j=0;j<c->nargs;j++)if(!swpl_trace_candidate((const void*)(uintptr_t)(uint64_t)c->args[j],work,capacity,used,0))return 0;
    }
    if(c->state==2&&!swpl_trace_candidate((const void*)(uintptr_t)(uint64_t)c->result,work,capacity,used,0))return 0;
  }
  return 1;
}
static void swpl_coro_switch_to_caller(SwplCoro *c){
#if defined(_WIN32)
  SwitchToFiber(c->caller_fiber);
#elif defined(SWPL_CORO_PTHREAD)
  /* Runs on the coroutine thread. Hand control back to the driver and
   * park until it resumes us. A finished coroutine (state==2, set by
   * swpl_coro_finish before switching) exits its thread instead of
   * parking: it is never resumed, and exiting lets the driver join it
   * and release the thread stack. */
  pthread_mutex_lock(&c->mutex);
  c->yield_flag=1;
  pthread_cond_broadcast(&c->cond);
  if(c->state==2){
    pthread_mutex_unlock(&c->mutex);
    pthread_exit(NULL);
  }
  while(!c->resume_flag)pthread_cond_wait(&c->cond,&c->mutex);
  c->resume_flag=0;
  pthread_mutex_unlock(&c->mutex);
#else
  swapcontext(&c->ctx,&c->caller_ctx);
#endif
}
static void swpl_coro_yield_now(void){
  SwplCoro *c=swpl_current_coro;
  if(!c)return;
  swpl_coro_switch_to_caller(c);
}
static int64_t swpl_sleep_ms_raw(int64_t ms){
#if defined(_WIN32)
  while(ms>0){DWORD part=(DWORD)(ms>UINT32_MAX?UINT32_MAX:ms);Sleep(part);ms-=part;}return 1;
#else
  while(ms>0){
    int64_t part=ms>INT64_C(86400000)?INT64_C(86400000):ms;
    struct timespec req={(time_t)(part/1000),(long)((part%1000)*1000000)};
    while(nanosleep(&req,&req)!=0){
      if(errno==EINTR)continue;
      swpl_exception_raise_named("OSError","unable to sleep");
      return 0;
    }
    ms-=part;
  }
  return 1;
#endif
}
int64_t swpl_coro_create(int64_t entry_bits,int64_t nargs){
  if(nargs<0){swpl_exception_raise_named("ValueError","coroutine argument count must be non-negative");return -1;}
  SwplCoro *c=(SwplCoro*)calloc(1,sizeof(*c));
  if(!c){swpl_exception_raise_named("MemoryError","unable to allocate coroutine");return -1;}
  c->entry=(SwplCoroEntry)(uintptr_t)entry_bits;
  c->nargs=nargs;
  c->args=(int64_t*)calloc((size_t)(nargs>0?nargs:1),sizeof(int64_t));
  c->err_type=-1;c->err_msg=-1;
  if(!c->args){free(c);swpl_exception_raise_named("MemoryError","unable to allocate coroutine arguments");return -1;}
#if defined(SWPL_CORO_PTHREAD)
  if(pthread_mutex_init(&c->mutex,NULL)!=0){
    free(c->args);free(c);
    swpl_exception_raise_named("MemoryError","unable to initialize coroutine synchronization");
    return -1;
  }
  if(pthread_cond_init(&c->cond,NULL)!=0){
    pthread_mutex_destroy(&c->mutex);
    free(c->args);free(c);
    swpl_exception_raise_named("MemoryError","unable to initialize coroutine synchronization");
    return -1;
  }
  c->sync_ready=1;
#endif
#if !defined(_WIN32) && !defined(SWPL_CORO_PTHREAD)
  {
    /* 8 MiB usable stack behind a PROT_NONE guard page (stacks grow down).
     * mmap keeps a spawn-many-coroutines loop from costing 8 MiB of RSS each
     * (pages are only touched near the top), and the guard page turns a stack
     * overflow into a fault at the boundary instead of silent heap corruption.
     * malloc is the fallback where mmap/mprotect are unavailable. */
    const size_t usable=(size_t)8*1024*1024;
    long page=sysconf(_SC_PAGESIZE);
    size_t guard=page>0?(size_t)page:4096;
    size_t rounded=(usable+guard-1)/guard*guard;
    void *map=mmap(NULL,guard+rounded,PROT_READ|PROT_WRITE,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);
    if(map!=MAP_FAILED&&mprotect(map,guard,PROT_NONE)!=0){munmap(map,guard+rounded);map=MAP_FAILED;}
    if(map!=MAP_FAILED){
      c->stack_map=map;c->stack_map_len=guard+rounded;
      c->stack=(char*)map+guard;c->stack_usable=rounded;
    }else{
      c->stack=malloc(usable);
      if(!c->stack){free(c->args);free(c);swpl_exception_raise_named("MemoryError","unable to allocate coroutine stack");return -1;}
      c->stack_usable=usable;
    }
  }
#endif
  if(swpl_coro_count==swpl_coro_cap){
    size_t ncap=swpl_coro_cap?swpl_coro_cap*2:64;
    SwplCoro **next=(SwplCoro**)realloc(swpl_coros,ncap*sizeof(*next));
    if(!next){swpl_coro_release_stack(c);free(c->args);free(c);swpl_exception_raise_named("MemoryError","unable to register coroutine");return -1;}
    swpl_coros=next;swpl_coro_cap=ncap;
  }
  c->id=(int64_t)swpl_coro_count+1;
  swpl_coros[swpl_coro_count++]=c;
  return c->id;
}
void swpl_coro_set_arg(int64_t coro_id,int64_t index,int64_t value){
  SwplCoro *c=swpl_coro_lookup(coro_id);
  if(!c||index<0||index>=c->nargs){swpl_exception_raise_named("ValueError","coroutine argument index out of range");return;}
  c->args[index]=value;
}
int64_t swpl_coro_args(int64_t coro_id){
  SwplCoro *c=swpl_coro_lookup(coro_id);
  if(!c){swpl_exception_raise_named("ValueError","invalid coroutine handle");return 0;}
  return (int64_t)(uintptr_t)c->args;
}
void swpl_coro_finish(int64_t coro_id,int64_t result_bits){
  SwplCoro *c=swpl_coro_lookup(coro_id);
  if(!c)abort();
  c->result=result_bits;
  c->state=2;
  if(swpl_current_exception_type>=0){
    c->err_type=swpl_current_exception_type;
    c->err_msg=swpl_current_exception_message;
    swpl_exception_clear();
  }
  swpl_coro_switch_to_caller(c);
  abort(); /* a finished coroutine is never resumed */
}
#if !defined(_WIN32) && !defined(SWPL_CORO_PTHREAD)
static void swpl_coro_entry_trampoline(void){
  SwplCoro *c=swpl_starting_coro;
  swpl_current_coro=c;
  if(c&&c->entry)c->entry(c->id);
  abort();
}
#endif
#if defined(_WIN32)
static void CALLBACK swpl_coro_fiber_entry(void *param){
  SwplCoro *c=(SwplCoro*)param;
  swpl_current_coro=c;
  if(c&&c->entry)c->entry(c->id);
  abort();
}
#endif
#if defined(SWPL_CORO_PTHREAD)
static void *swpl_coro_thread_entry(void *param){
  SwplCoro *c=(SwplCoro*)param;
  swpl_current_coro=c;
  /* Park until the driver first resumes us, mirroring the ucontext
   * trampoline which only starts running after the first swapcontext.
   * The exception handler top and pending-exception flags are
   * thread-local and start clear on this thread, which is exactly the
   * isolation the ucontext backend achieves by clearing the resumer's
   * handler around the swap. */
  pthread_mutex_lock(&c->mutex);
  while(!c->resume_flag)pthread_cond_wait(&c->cond,&c->mutex);
  c->resume_flag=0;
  pthread_mutex_unlock(&c->mutex);
  if(c&&c->entry)c->entry(c->id);
  abort();
}
#endif
static int64_t swpl_coro_drive(SwplCoro *c){
  SwplCoro *prev=swpl_current_coro;
  while(c->state!=2){
    if(c->wake_ns>0){
      int64_t now=swpl_time_monotonic_ns();
      if(now>=0&&now<c->wake_ns){
        int64_t wait_ms=(c->wake_ns-now+INT64_C(999999))/INT64_C(1000000);
        if(wait_ms>0)swpl_sleep_ms_raw(wait_ms);
        continue;
      }
      c->wake_ns=0;
    }
    c->state=1;
#if defined(_WIN32)
    if(!c->fiber){
      c->fiber=CreateFiber((size_t)8*1024*1024,swpl_coro_fiber_entry,c);
      if(!c->fiber){swpl_exception_raise_named("MemoryError","unable to allocate coroutine stack");c->state=2;c->err_type=0;swpl_coro_release_stack(c);return 0;}
    }
    c->caller_fiber=GetCurrentFiber();
    /* A raise inside the coroutine must not longjmp into a C handler frame
     * that lives on the resumer's stack; the pending flag + coro finish
     * capture carry the exception back to the await site instead. */
    SwplExceptionHandler *saved_handler=swpl_exception_handler_top;
    swpl_exception_handler_top=NULL;
    swpl_current_coro=c;
    SwitchToFiber(c->fiber);
    swpl_exception_handler_top=saved_handler;
    swpl_current_coro=prev;
#elif defined(SWPL_CORO_PTHREAD)
    (void)prev; /* driver TLS current-coroutine stays as-is (see below) */
    if(!c->thread_created){
      if(!c->sync_ready){swpl_exception_raise_named("RuntimeError","unable to initialize coroutine");c->state=2;c->err_type=0;swpl_coro_release_stack(c);return 0;}
      pthread_attr_t attr;
      if(pthread_attr_init(&attr)!=0){swpl_exception_raise_named("MemoryError","unable to allocate coroutine stack");c->state=2;c->err_type=0;swpl_coro_release_stack(c);return 0;}
      /* Match the 8 MiB stacks of the other backends; secondary-thread
       * defaults (e.g. 512 KiB on macOS) are far too small. */
      if(pthread_attr_setstacksize(&attr,(size_t)8*1024*1024)!=0){
        pthread_attr_destroy(&attr);
        swpl_exception_raise_named("MemoryError","unable to allocate coroutine stack");
        c->state=2;c->err_type=0;swpl_coro_release_stack(c);return 0;
      }
      int create_rc=pthread_create(&c->thread,&attr,swpl_coro_thread_entry,c);
      pthread_attr_destroy(&attr);
      if(create_rc!=0){swpl_exception_raise_named("MemoryError","unable to allocate coroutine stack");c->state=2;c->err_type=0;swpl_coro_release_stack(c);return 0;}
      c->thread_created=1;
    }
    /* Resume the coroutine thread and park the driver until it yields or
     * finishes. The driver thread's own current-coroutine pointer (its
     * TLS) intentionally stays untouched: when a coroutine awaits another
     * coroutine, the awaited one's yields return to *this* thread, whose
     * swpl_current_coro already names the awaiting coroutine. */
    pthread_mutex_lock(&c->mutex);
    c->yield_flag=0;
    c->resume_flag=1;
    pthread_cond_broadcast(&c->cond);
    while(!c->yield_flag)pthread_cond_wait(&c->cond,&c->mutex);
    c->yield_flag=0;
    pthread_mutex_unlock(&c->mutex);
#else
    if(!c->started){
      if(getcontext(&c->ctx)!=0){swpl_exception_raise_named("RuntimeError","unable to initialize coroutine");c->state=2;swpl_coro_release_stack(c);return 0;}
      c->ctx.uc_stack.ss_sp=c->stack;
      c->ctx.uc_stack.ss_size=c->stack_usable?c->stack_usable:(size_t)8*1024*1024;
      c->ctx.uc_link=NULL;
      swpl_starting_coro=c;
      makecontext(&c->ctx,swpl_coro_entry_trampoline,0);
      c->started=1;
    }
    /* Keep resumer-side C exception handlers out of the coroutine: a raise
     * inside it must surface through the pending flag and be captured by
     * swpl_coro_finish, not longjmp across contexts. */
    SwplExceptionHandler *saved_handler=swpl_exception_handler_top;
    swpl_exception_handler_top=NULL;
    swpl_current_coro=c;
    swapcontext(&c->caller_ctx,&c->ctx);
    swpl_exception_handler_top=saved_handler;
    swpl_current_coro=prev;
#endif
  }
  /* Finished: the stack is dead. Freeing it here (in the resumer, after the
   * context switch back) is what keeps a loop spawning one coroutine per
   * iteration from accumulating 8 MiB per coroutine for the whole process. */
  swpl_coro_release_stack(c);
  return c->result;
}
int64_t swpl_coro_await(int64_t coro_id){
  SwplCoro *c=swpl_coro_lookup(coro_id);
  if(!c){swpl_exception_raise_named("ValueError","await expects a valid coroutine handle");return 0;}
  int64_t result=swpl_coro_drive(c);
  if(c->err_type>=0)swpl_exception_raise(c->err_type,c->err_msg);
  return result;
}
int64_t swpl_coro_done(int64_t coro_id){
  SwplCoro *c=swpl_coro_lookup(coro_id);
  return (c&&c->state==2)?1:0;
}
int64_t swpl_coro_yield(void){
  if(!swpl_current_coro)return 0;
  swpl_current_coro->wake_ns=0;
  swpl_coro_yield_now();
  return 1;
}
int64_t swpl_time_sleep_ms(int64_t ms){
  if(ms<0){swpl_exception_raise_named("ValueError","sleep duration must be non-negative");return 0;}
  if(swpl_current_coro){
    int64_t now=swpl_time_monotonic_ns();
    if(now<0||ms>(INT64_MAX-now)/INT64_C(1000000))swpl_current_coro->wake_ns=INT64_MAX;
    else swpl_current_coro->wake_ns=now+ms*INT64_C(1000000);
    swpl_coro_yield_now();
    return 1;
  }
  return swpl_sleep_ms_raw(ms);
}


/* Process metadata is captured once by the generated executable entry point. */void swpl_sys_init(int argc,char **argv){swpl_process_argc=argc<0?0:argc;swpl_process_argv=argv;}
void swpl_sys_set_version(const char *version){if(!version){swpl_exception_raise_named("ValueError","runtime version cannot be null");return;}swpl_runtime_version=version;}
int64_t swpl_sys_argc(void){return (int64_t)swpl_process_argc;}
int64_t swpl_sys_argv_id(int64_t index){
  if(index<0||index>=swpl_process_argc){swpl_exception_raise_named("IndexError","sys.argv index out of range");return -1;}
  const char *value=swpl_process_argv&&swpl_process_argv[index]?swpl_process_argv[index]:"";
  size_t n=strlen(value);char *copy=(char*)malloc(n+1);if(!copy)return -1;memcpy(copy,value,n+1);return swpl_string_store_owned(copy);
}
int64_t swpl_sys_platform_id(void){
#if defined(_WIN32)
  const char *platform="win32";
#elif defined(__APPLE__)
  const char *platform="darwin";
#elif defined(__ANDROID__)
  const char *platform="android";
#elif defined(__linux__)
  const char *platform="linux";
#elif defined(__FreeBSD__)
  const char *platform="freebsd";
#else
  const char *platform="unknown";
#endif
  size_t n=strlen(platform);char *copy=(char*)malloc(n+1);if(!copy)return -1;memcpy(copy,platform,n+1);return swpl_string_store_owned(copy);
}
int64_t swpl_sys_version_id(void){
  size_t n=strlen(swpl_runtime_version);char *copy=(char*)malloc(n+1);if(!copy){swpl_exception_raise_named("MemoryError","unable to allocate runtime version string");return -1;}memcpy(copy,swpl_runtime_version,n+1);return swpl_string_store_owned(copy);
}

static SwplFileHandle *swpl_file_lookup(int64_t id){
  for(SwplFileHandle*f=swpl_files;f;f=f->next)if(f->id==id)return f;
  return NULL;
}
static SwplFileHandle *swpl_file_require(int64_t id){
  SwplFileHandle*f=swpl_file_lookup(id);
  if(!f||!f->stream){swpl_exception_raise_named("ValueError","file handle is invalid or closed");return NULL;}
  return f;
}
int64_t swpl_file_open_ids(int64_t path_id,int64_t mode_id){
  const char*path=swpl_string_lookup(path_id),*mode=swpl_string_lookup(mode_id);
  if(!path||!mode){swpl_exception_raise_named("ValueError","file path and mode must be valid strings");return -1;}
  if(strcmp(mode,"r")&&strcmp(mode,"w")&&strcmp(mode,"a")&&strcmp(mode,"r+")&&strcmp(mode,"w+")&&strcmp(mode,"a+")){
    swpl_exception_raise_named("ValueError","file mode must be r, w, a, r+, w+, or a+");return -1;
  }
  FILE*stream=fopen(path,mode);
  if(!stream){swpl_exception_raise_named("OSError","unable to open file");return -1;}
  if(next_file_id<=0||next_file_id==INT64_MAX){fclose(stream);swpl_exception_raise_named("OverflowError","file handle identifier space exhausted");return -1;}
  SwplFileHandle*handle=(SwplFileHandle*)malloc(sizeof(*handle));
  if(!handle){fclose(stream);swpl_exception_raise_named("MemoryError","unable to allocate file handle");return -1;}
  handle->id=next_file_id++;handle->stream=stream;handle->next=swpl_files;swpl_files=handle;swpl_register_shutdown();return handle->id;
}
static int64_t swpl_file_read_impl(int64_t id,int64_t count,int line_mode){
  SwplFileHandle*handle=swpl_file_require(id);if(!handle)return -1;
  if(count< -1){swpl_exception_raise_named("ValueError","read size must be -1 or non-negative");return -1;}
  size_t capacity=256,length=0;
  if(count>=0){uint64_t requested=(uint64_t)count;if(requested>=SIZE_MAX){swpl_exception_raise_named("OverflowError","requested read size is too large");return -1;}if(requested+1>capacity)capacity=(size_t)requested+1;}
  char*buffer=(char*)malloc(capacity);if(!buffer){swpl_exception_raise_named("MemoryError","unable to allocate file read buffer");return -1;}
  while(line_mode||count<0||(uint64_t)length<(uint64_t)count){
    int ch=fgetc(handle->stream);
    if(ch==EOF){if(ferror(handle->stream)){free(buffer);swpl_exception_raise_named("OSError","file read failed");return -1;}break;}
    if(ch==0){free(buffer);swpl_exception_raise_named("ValueError","file contains NUL; binary reads are not supported");return -1;}
    if(length+1>=capacity){if(capacity>SIZE_MAX/2){free(buffer);swpl_exception_raise_named("OverflowError","file read buffer size overflow");return -1;}size_t next=capacity*2;char*grown=(char*)realloc(buffer,next);if(!grown){free(buffer);swpl_exception_raise_named("MemoryError","unable to grow file read buffer");return -1;}buffer=grown;capacity=next;}
    buffer[length++]=(char)ch;
    if(line_mode&&ch=='\n')break;
  }
  buffer[length]='\0';return swpl_string_store_owned(buffer);
}
int64_t swpl_file_read(int64_t handle,int64_t count){return swpl_file_read_impl(handle,count,0);}
int64_t swpl_file_readline(int64_t handle){return swpl_file_read_impl(handle,-1,1);}
int64_t swpl_file_write(int64_t id,int64_t text_id){
  SwplFileHandle*handle=swpl_file_require(id);if(!handle)return -1;
  const char*text=swpl_string_lookup(text_id);if(!text){swpl_exception_raise_named("ValueError","write expects a valid string");return -1;}
  size_t length=strlen(text);size_t written=fwrite(text,1,length,handle->stream);
  if(written!=length){swpl_exception_raise_named("OSError","file write failed");return -1;}
  if(written>(size_t)INT64_MAX){swpl_exception_raise_named("OverflowError","write result exceeds int64");return -1;}
  return (int64_t)written;
}
int64_t swpl_file_seek(int64_t id,int64_t offset,int64_t whence){
  SwplFileHandle*handle=swpl_file_require(id);if(!handle)return -1;
  if(whence<0||whence>2){swpl_exception_raise_named("ValueError","seek origin must be 0, 1, or 2");return -1;}
#if defined(_WIN32)
  if(_fseeki64(handle->stream,offset,(int)whence)!=0){swpl_exception_raise_named("OSError","file seek failed");return -1;}
  int64_t position=(int64_t)_ftelli64(handle->stream);
#else
  if(offset<LONG_MIN||offset>LONG_MAX||fseek(handle->stream,(long)offset,(int)whence)!=0){swpl_exception_raise_named("OSError","file seek failed");return -1;}
  long position=ftell(handle->stream);
#endif
  if(position<0){swpl_exception_raise_named("OSError","file position query failed");return -1;}
  return (int64_t)position;
}
int64_t swpl_file_tell(int64_t id){
  SwplFileHandle*handle=swpl_file_require(id);if(!handle)return -1;
#if defined(_WIN32)
  int64_t position=(int64_t)_ftelli64(handle->stream);
#else
  long position=ftell(handle->stream);
#endif
  if(position<0){swpl_exception_raise_named("OSError","file position query failed");return -1;}
  return (int64_t)position;
}
int64_t swpl_file_flush(int64_t id){
  SwplFileHandle*handle=swpl_file_require(id);if(!handle)return 0;
  if(fflush(handle->stream)!=0){swpl_exception_raise_named("OSError","file flush failed");return 0;}
  return 1;
}
int64_t swpl_file_close(int64_t id){
  SwplFileHandle*handle=swpl_file_lookup(id);
  if(!handle||!handle->stream){swpl_exception_raise_named("ValueError","file handle is invalid or already closed");return 0;}
  FILE*stream=handle->stream;handle->stream=NULL;
  if(fclose(stream)!=0){swpl_exception_raise_named("OSError","file close failed");return 0;}
  return 1;
}
static int swpl_tcp_initialize(void){
#if defined(_WIN32)
  if(!swpl_winsock_started){WSADATA data;int status=WSAStartup(MAKEWORD(2,2),&data);if(status!=0){swpl_exception_raise_named("OSError","Winsock initialization failed");return 0;}swpl_winsock_started=1;swpl_register_shutdown();}
#else
  swpl_register_shutdown();
#endif
  return 1;
}
static SwplTcpHandle *swpl_tcp_lookup(int64_t id){
  for(SwplTcpHandle*h=swpl_tcp_handles;h;h=h->next)if(h->id==id)return h;
  return NULL;
}
static SwplTcpHandle *swpl_tcp_require(int64_t id){
  SwplTcpHandle*h=swpl_tcp_lookup(id);
  if(!h||h->socket==SWPL_INVALID_SOCKET){swpl_exception_raise_named("ValueError","TCP handle is invalid or closed");return NULL;}
  return h;
}
static int64_t swpl_tcp_register(SwplSocket socket_value){
  if(socket_value==SWPL_INVALID_SOCKET)return -1;
  if(next_tcp_id<=0||next_tcp_id==INT64_MAX){
#if defined(_WIN32)
    closesocket(socket_value);
#else
    close(socket_value);
#endif
    swpl_exception_raise_named("OverflowError","TCP handle identifier space exhausted");return -1;
  }
  SwplTcpHandle*h=(SwplTcpHandle*)calloc(1,sizeof(*h));
  if(!h){
#if defined(_WIN32)
    closesocket(socket_value);
#else
    close(socket_value);
#endif
    swpl_exception_raise_named("MemoryError","unable to allocate TCP handle");return -1;
  }
  h->id=next_tcp_id++;h->socket=socket_value;h->next=swpl_tcp_handles;swpl_tcp_handles=h;return h->id;
}
static SwplSocket swpl_socket_connect_address(const struct addrinfo*address,int64_t timeout_ms){
  SwplSocket candidate=socket(address->ai_family,address->ai_socktype,address->ai_protocol);
  if(candidate==SWPL_INVALID_SOCKET)return SWPL_INVALID_SOCKET;
  /* Request/response workloads (HTTP especially) must not pay the
   * Nagle x delayed-ACK stall (~40-50 ms per exchange): disable Nagle
   * on client sockets, like curl/requests transports do. */
  {int nodelay=1;(void)setsockopt(candidate,IPPROTO_TCP,TCP_NODELAY,(const char*)&nodelay,(int)sizeof(nodelay));}
  if(timeout_ms==0){
    if(connect(candidate,address->ai_addr,(int)address->ai_addrlen)==0)return candidate;
  }else{
#if defined(_WIN32)
    u_long nonblocking=1;
    if(ioctlsocket(candidate,FIONBIO,&nonblocking)!=0)goto socket_connect_failed;
    int status=connect(candidate,address->ai_addr,(int)address->ai_addrlen);
    if(status==0)goto socket_connect_ready;
    if(WSAGetLastError()!=WSAEWOULDBLOCK)goto socket_connect_failed;
    fd_set writable;FD_ZERO(&writable);FD_SET(candidate,&writable);
    struct timeval timeout={(long)(timeout_ms/1000),(long)((timeout_ms%1000)*1000)};
    status=select(0,NULL,&writable,NULL,&timeout);
    if(status<=0)goto socket_connect_failed;
    int error=0;int error_size=(int)sizeof(error);
    if(getsockopt(candidate,SOL_SOCKET,SO_ERROR,(char*)&error,&error_size)!=0||error!=0)goto socket_connect_failed;
socket_connect_ready:
    nonblocking=0;
    if(ioctlsocket(candidate,FIONBIO,&nonblocking)!=0)goto socket_connect_failed;
    return candidate;
#else
    int flags=fcntl(candidate,F_GETFL,0);
    if(flags<0||fcntl(candidate,F_SETFL,flags|O_NONBLOCK)<0)goto socket_connect_failed;
    int status=connect(candidate,address->ai_addr,(socklen_t)address->ai_addrlen);
    if(status<0&&errno!=EINPROGRESS)goto socket_connect_failed;
    if(status<0){
      fd_set writable;FD_ZERO(&writable);FD_SET(candidate,&writable);
      struct timeval timeout={(time_t)(timeout_ms/1000),(suseconds_t)((timeout_ms%1000)*1000)};
      status=select(candidate+1,NULL,&writable,NULL,&timeout);
      if(status<=0)goto socket_connect_failed;
      int error=0;socklen_t error_size=(socklen_t)sizeof(error);
      if(getsockopt(candidate,SOL_SOCKET,SO_ERROR,&error,&error_size)!=0||error!=0)goto socket_connect_failed;
    }
    if(fcntl(candidate,F_SETFL,flags)<0)goto socket_connect_failed;
    return candidate;
#endif
  }
socket_connect_failed:
#if defined(_WIN32)
  closesocket(candidate);
#else
  close(candidate);
#endif
  return SWPL_INVALID_SOCKET;
}
static int64_t swpl_tcp_open_address(int64_t host_id,int64_t port,int listening,int64_t timeout_ms){
  const char*host=swpl_string_lookup(host_id);
  if(!host){swpl_exception_raise_named("ValueError","TCP host must be a valid string");return -1;}
  if(port<0||port>65535){swpl_exception_raise_named("ValueError","TCP port must be between 0 and 65535");return -1;}
  if(timeout_ms<0){swpl_exception_raise_named("ValueError","TCP connect timeout must be non-negative milliseconds");return -1;}
  if(!swpl_tcp_initialize())return -1;
  char service[6];(void)snprintf(service,sizeof(service),"%u",(unsigned)port);
  struct addrinfo hints;memset(&hints,0,sizeof(hints));hints.ai_family=AF_UNSPEC;hints.ai_socktype=SOCK_STREAM;hints.ai_protocol=IPPROTO_TCP;
  if(listening)hints.ai_flags=AI_PASSIVE;
  struct addrinfo*addresses=NULL;
  int resolved=getaddrinfo(host[0]?host:NULL,service,&hints,&addresses);
  if(resolved!=0){swpl_exception_raise_named("OSError","unable to resolve TCP address");return -1;}
  SwplSocket connected=SWPL_INVALID_SOCKET;
  for(struct addrinfo*address=addresses;address;address=address->ai_next){
    if(listening){
      SwplSocket candidate=socket(address->ai_family,address->ai_socktype,address->ai_protocol);
      if(candidate==SWPL_INVALID_SOCKET)continue;
      int reuse=1;(void)setsockopt(candidate,SOL_SOCKET,SO_REUSEADDR,(const char*)&reuse,(int)sizeof(reuse));
      if(bind(candidate,address->ai_addr,(int)address->ai_addrlen)==0&&listen(candidate,SOMAXCONN)==0){connected=candidate;break;}
      #if defined(_WIN32)
      closesocket(candidate);
      #else
      close(candidate);
      #endif
    }else{
      connected=swpl_socket_connect_address(address,timeout_ms);
      if(connected!=SWPL_INVALID_SOCKET)break;
    }
  }
  freeaddrinfo(addresses);
  if(connected==SWPL_INVALID_SOCKET){swpl_exception_raise_named("OSError",listening?"unable to bind TCP listener":"unable to connect TCP socket");return -1;}
  return swpl_tcp_register(connected);
}
int64_t swpl_tcp_connect_ids(int64_t host_id,int64_t port){return swpl_tcp_open_address(host_id,port,0,0);}
int64_t swpl_tcp_connect_timeout_ids(int64_t host_id,int64_t port,int64_t timeout_ms){return swpl_tcp_open_address(host_id,port,0,timeout_ms);}
int64_t swpl_tcp_listen_ids(int64_t host_id,int64_t port){return swpl_tcp_open_address(host_id,port,1,0);}
int64_t swpl_tls_connect_ids(int64_t host_id,int64_t port,int64_t ca_file_id,int64_t timeout_ms){
  const char*host=swpl_string_lookup(host_id);
  const char*ca_file=swpl_string_lookup(ca_file_id);
  if(!host||!ca_file){swpl_exception_raise_named("ValueError","TLS connect expects valid host and CA strings");return -1;}
  if(timeout_ms<0){swpl_exception_raise_named("ValueError","TLS timeout must be non-negative milliseconds");return -1;}
#if !defined(SWPL_WITH_OPENSSL)
  (void)port;(void)timeout_ms;
  swpl_exception_raise_named("OSError","TLS support is unavailable: native build lacks OpenSSL");
  return -1;
#else
  int64_t id=swpl_tcp_connect_timeout_ids(host_id,port,timeout_ms);
  if(id<0)return -1;
  SwplTcpHandle*handle=swpl_tcp_lookup(id);
  if(timeout_ms>0&&!swpl_tcp_set_timeout(id,timeout_ms,timeout_ms))goto tls_fail;
  SSL_CTX*context=SSL_CTX_new(TLS_client_method());
  if(!context){swpl_exception_raise_named("OSError","unable to create TLS client context");goto tls_fail;}
  SSL_CTX_set_min_proto_version(context,TLS1_2_VERSION);
  SSL_CTX_set_verify(context,SSL_VERIFY_PEER,NULL);
  if((ca_file[0]&&SSL_CTX_load_verify_locations(context,ca_file,NULL)!=1)||
     (!ca_file[0]&&SSL_CTX_set_default_verify_paths(context)!=1)){
    SSL_CTX_free(context);swpl_exception_raise_named("OSError","unable to load TLS trust roots");goto tls_fail;
  }
  SSL*session=SSL_new(context);
  if(!session){SSL_CTX_free(context);swpl_exception_raise_named("OSError","unable to create TLS session");goto tls_fail;}
  struct in_addr ipv4;struct in6_addr ipv6;
  int is_ip=inet_pton(AF_INET,host,&ipv4)==1||inet_pton(AF_INET6,host,&ipv6)==1;
  X509_VERIFY_PARAM*verify=SSL_get0_param(session);
  if(SSL_set_fd(session,(int)handle->socket)!=1||
     (!is_ip&&SSL_set_tlsext_host_name(session,host)!=1)||
     (is_ip?X509_VERIFY_PARAM_set1_ip_asc(verify,host)!=1:
       X509_VERIFY_PARAM_set1_host(verify,host,0)!=1)){
    SSL_free(session);SSL_CTX_free(context);swpl_exception_raise_named("OSError","unable to configure TLS peer verification");goto tls_fail;
  }
  if(SSL_connect(session)!=1){
    SSL_free(session);SSL_CTX_free(context);swpl_exception_raise_named("OSError","TLS handshake or certificate verification failed");goto tls_fail;
  }
  handle->tls_context=context;handle->tls_session=session;
  return id;
tls_fail:
  if(handle&&handle->socket!=SWPL_INVALID_SOCKET){
#if defined(_WIN32)
    closesocket(handle->socket);
#else
    close(handle->socket);
#endif
    handle->socket=SWPL_INVALID_SOCKET;
  }
  return -1;
#endif
}
int64_t swpl_tcp_accept(int64_t id){
  SwplTcpHandle*listener=swpl_tcp_require(id);if(!listener)return -1;
  SwplSocket client=accept(listener->socket,NULL,NULL);
  if(client==SWPL_INVALID_SOCKET){swpl_exception_raise_named("OSError","TCP accept failed");return -1;}
  return swpl_tcp_register(client);
}
static int64_t swpl_transport_send(SwplTcpHandle*handle,const unsigned char*buffer,size_t length){
#if defined(SWPL_WITH_OPENSSL)
  if(handle->tls_session){
    int amount=(int)(length>(size_t)INT_MAX?INT_MAX:length);
    int sent=SSL_write(handle->tls_session,buffer,amount);
    return sent>0?(int64_t)sent:-1;
  }
#endif
#if defined(_WIN32)
  return (int64_t)send(handle->socket,(const char*)buffer,(int)(length>(size_t)INT_MAX?INT_MAX:length),0);
#else
  int flags=0;
#if defined(MSG_NOSIGNAL)
  flags=MSG_NOSIGNAL;
#endif
  return (int64_t)send(handle->socket,buffer,length,flags);
#endif
}
static int64_t swpl_transport_recv(SwplTcpHandle*handle,unsigned char*buffer,size_t capacity){
  if(capacity==0)return 0;
#if defined(SWPL_WITH_OPENSSL)
  if(handle->tls_session){
    int amount=(int)(capacity>(size_t)INT_MAX?INT_MAX:capacity);
    int received=SSL_read(handle->tls_session,buffer,amount);
    if(received>0)return received;
    int saved_errno=errno;
    int error=SSL_get_error(handle->tls_session,received);
    if(error==SSL_ERROR_ZERO_RETURN)return 0;
    /* A clean TCP FIN without a TLS close_notify surfaces as SYSCALL with
     * ret==0; for stream readers that is simply end of file. */
    if(error==SSL_ERROR_SYSCALL&&received==0&&saved_errno==0)return 0;
    return -1;
  }
#endif
#if defined(_WIN32)
  return (int64_t)recv(handle->socket,(char*)buffer,(int)(capacity>(size_t)INT_MAX?INT_MAX:capacity),0);
#else
  return (int64_t)recv(handle->socket,buffer,capacity,0);
#endif
}
int64_t swpl_tcp_send(int64_t id,int64_t text_id){
  SwplTcpHandle*handle=swpl_tcp_require(id);if(!handle)return -1;
  const char*text=swpl_string_lookup(text_id);if(!text){swpl_exception_raise_named("ValueError","TCP send expects a valid string");return -1;}
  size_t length=strlen(text);
  if(length>(size_t)INT_MAX){swpl_exception_raise_named("OverflowError","TCP send payload exceeds platform limit");return -1;}
  int64_t sent=swpl_transport_send(handle,(const unsigned char*)text,length);
  if(sent<0){swpl_exception_raise_named("OSError","TCP send failed");return -1;}
  return sent;
}
int64_t swpl_tcp_recv(int64_t id,int64_t count){
  SwplTcpHandle*handle=swpl_tcp_require(id);if(!handle)return -1;
  if(count<0||(uint64_t)count>=(uint64_t)SIZE_MAX||(uint64_t)count>(uint64_t)INT_MAX){swpl_exception_raise_named("ValueError","TCP receive size must fit the platform buffer limit");return -1;}
  size_t capacity=(size_t)count;
  char*buffer=(char*)malloc(capacity+1);if(!buffer){swpl_exception_raise_named("MemoryError","unable to allocate TCP receive buffer");return -1;}
  int64_t received=swpl_transport_recv(handle,(unsigned char*)buffer,capacity);
  if(received<0){free(buffer);swpl_exception_raise_named("OSError","TCP receive failed");return -1;}
  if(memchr(buffer,0,(size_t)received)!=NULL){free(buffer);swpl_exception_raise_named("ValueError","TCP payload contains NUL; binary sockets are not supported");return -1;}
  buffer[received]='\0';return swpl_string_store_owned(buffer);
}
int64_t swpl_tcp_local_port(int64_t id){
  SwplTcpHandle*handle=swpl_tcp_require(id);if(!handle)return -1;
  struct sockaddr_storage address;
#if defined(_WIN32)
  int length=(int)sizeof(address);
  if(getsockname(handle->socket,(struct sockaddr*)&address,&length)!=0){swpl_exception_raise_named("OSError","TCP local address query failed");return -1;}
#else
  socklen_t length=(socklen_t)sizeof(address);
  if(getsockname(handle->socket,(struct sockaddr*)&address,&length)!=0){swpl_exception_raise_named("OSError","TCP local address query failed");return -1;}
#endif
  if(address.ss_family==AF_INET)return (int64_t)ntohs(((struct sockaddr_in*)&address)->sin_port);
  if(address.ss_family==AF_INET6)return (int64_t)ntohs(((struct sockaddr_in6*)&address)->sin6_port);
  swpl_exception_raise_named("OSError","unsupported TCP local address family");return -1;
}
int64_t swpl_tcp_close(int64_t id){
  swpl_http_pool_forget(id);
  SwplTcpHandle*handle=swpl_tcp_require(id);if(!handle)return 0;
  free(handle->http_leftover);handle->http_leftover=NULL;handle->http_leftover_len=handle->http_leftover_cap=0;
#if defined(SWPL_WITH_OPENSSL)
  if(handle->tls_session){SSL_shutdown(handle->tls_session);SSL_free(handle->tls_session);handle->tls_session=NULL;}
  if(handle->tls_context){SSL_CTX_free(handle->tls_context);handle->tls_context=NULL;}
#endif
  SwplSocket socket_value=handle->socket;handle->socket=SWPL_INVALID_SOCKET;
#if defined(_WIN32)
  if(closesocket(socket_value)!=0){swpl_exception_raise_named("OSError","TCP close failed");return 0;}
#else
  if(close(socket_value)!=0){swpl_exception_raise_named("OSError","TCP close failed");return 0;}
#endif
  return 1;
}
static int64_t swpl_socket_send_bytes(SwplTcpHandle*handle,SwplNativeList*bytes){
  if(!handle||!bytes){swpl_exception_raise_named("TypeError","socket send expects a socket and byte list");return -1;}
  if(bytes->len>(size_t)INT_MAX){swpl_exception_raise_named("OverflowError","socket payload exceeds platform limit");return -1;}
  unsigned char*buffer=(unsigned char*)malloc(bytes->len?bytes->len:1);
  if(!buffer){swpl_exception_raise_named("MemoryError","unable to allocate socket send buffer");return -1;}
  for(size_t i=0;i<bytes->len;i++){
    if(bytes->items[i]<0||bytes->items[i]>255){free(buffer);swpl_exception_raise_named("ValueError","byte values must be between 0 and 255");return -1;}
    buffer[i]=(unsigned char)bytes->items[i];
  }
  int64_t sent=swpl_transport_send(handle,buffer,bytes->len);
  free(buffer);
  if(sent<0){swpl_exception_raise_named("OSError","socket send failed");return -1;}
  return sent;
}
int64_t swpl_tcp_send_bytes(int64_t id,void*bytes_value){
  SwplTcpHandle*handle=swpl_tcp_require(id);if(!handle)return -1;
  return swpl_socket_send_bytes(handle,swpl_find_native_list(bytes_value));
}
static SwplNativeList*swpl_socket_recv_bytes(SwplTcpHandle*handle,int64_t count){
  if(count<0||(uint64_t)count>(uint64_t)INT_MAX){swpl_exception_raise_named("ValueError","socket receive size must be between zero and the platform limit");return NULL;}
  size_t capacity=(size_t)count;
  unsigned char*buffer=(unsigned char*)malloc(capacity?capacity:1);
  if(!buffer){swpl_exception_raise_named("MemoryError","unable to allocate socket receive buffer");return NULL;}
  int64_t received=swpl_transport_recv(handle,buffer,capacity);
  if(received<0){free(buffer);swpl_exception_raise_named("OSError","socket receive failed");return NULL;}
  SwplNativeList*result=(SwplNativeList*)swpl_list_new();
  if(!result){free(buffer);return NULL;}
  for(int64_t i=0;i<(int64_t)received;i++)swpl_list_push(result,(int64_t)buffer[i]);
  free(buffer);
  return result;
}
void*swpl_tcp_recv_bytes(int64_t id,int64_t count){
  SwplTcpHandle*handle=swpl_tcp_require(id);if(!handle)return NULL;
  return swpl_socket_recv_bytes(handle,count);
}
int64_t swpl_tcp_set_timeout(int64_t id,int64_t read_ms,int64_t write_ms){
  SwplTcpHandle*handle=swpl_tcp_require(id);if(!handle)return 0;
  if(read_ms<0||write_ms<0){swpl_exception_raise_named("ValueError","socket timeouts must be non-negative milliseconds");return 0;}
#if defined(_WIN32)
  DWORD read_timeout=(DWORD)(read_ms>UINT32_MAX?UINT32_MAX:read_ms);
  DWORD write_timeout=(DWORD)(write_ms>UINT32_MAX?UINT32_MAX:write_ms);
  if(setsockopt(handle->socket,SOL_SOCKET,SO_RCVTIMEO,(const char*)&read_timeout,sizeof(read_timeout))!=0||
     setsockopt(handle->socket,SOL_SOCKET,SO_SNDTIMEO,(const char*)&write_timeout,sizeof(write_timeout))!=0){
#else
  struct timeval read_timeout={(time_t)(read_ms/1000),(suseconds_t)((read_ms%1000)*1000)};
  struct timeval write_timeout={(time_t)(write_ms/1000),(suseconds_t)((write_ms%1000)*1000)};
  if(setsockopt(handle->socket,SOL_SOCKET,SO_RCVTIMEO,&read_timeout,sizeof(read_timeout))!=0||
     setsockopt(handle->socket,SOL_SOCKET,SO_SNDTIMEO,&write_timeout,sizeof(write_timeout))!=0){
#endif
    swpl_exception_raise_named("OSError","unable to set socket timeout");return 0;
  }
  return 1;
}
/* ---- WebSocket (RFC 6455) over the TCP/TLS transport ---- */
static int64_t next_ws_id=1;
static SwplWsHandle *swpl_ws_lookup(int64_t id){
  for(SwplWsHandle*h=swpl_ws_handles;h;h=h->next)if(h->id==id)return h;
  return NULL;
}
static SwplWsHandle *swpl_ws_require(int64_t id){
  SwplWsHandle*h=swpl_ws_lookup(id);
  if(!h){swpl_exception_raise_named("ValueError","WebSocket handle is invalid");return NULL;}
  return h;
}
static int swpl_ws_reserve(unsigned char **buf,size_t *cap,size_t need){
  if(need<=*cap)return 1;
  size_t next=*cap?*cap:256;
  while(next<need){if(next>SIZE_MAX/2){next=need;break;}next*=2;}
  unsigned char *grown=(unsigned char*)realloc(*buf,next);
  if(!grown)return 0;
  *buf=grown;*cap=next;return 1;
}
static int swpl_ws_append(unsigned char **buf,size_t *len,size_t *cap,const unsigned char *data,size_t count){
  if(count==0)return 1;
  if(!swpl_ws_reserve(buf,cap,*len+count+1))return 0;
  memcpy(*buf+*len,data,count);*len+=count;(*buf)[*len]=0;return 1;
}
static void swpl_ws_random_bytes(unsigned char *out,size_t count){
  FILE *urandom=fopen("/dev/urandom","rb");
  if(urandom){
    size_t got=fread(out,1,count,urandom);fclose(urandom);
    if(got==count)return;
  }
  static int seeded=0;
  if(!seeded){seeded=1;srand((unsigned)(time(NULL)^(long)getpid()));}
  for(size_t i=0;i<count;i++)out[i]=(unsigned char)(rand()&0xFF);
}
static char *swpl_ws_base64(const unsigned char *data,size_t length){
  static const char alphabet[]="ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  char *out=(char*)malloc(((length+2)/3)*4+1);
  if(!out)return NULL;
  size_t o=0;
  for(size_t i=0;i<length;i+=3){
    unsigned int b0=data[i];
    unsigned int b1=i+1<length?data[i+1]:0;
    unsigned int b2=i+2<length?data[i+2]:0;
    out[o++]=alphabet[b0>>2];
    out[o++]=alphabet[((b0&3)<<4)|(b1>>4)];
    out[o++]=i+1<length?alphabet[((b1&15)<<2)|(b2>>6)]:(char)'=';
    out[o++]=i+2<length?alphabet[b2&63]:(char)'=';
  }
  out[o]='\0';return out;
}
static void swpl_ws_sha1(const unsigned char *data,size_t length,unsigned char digest[20]){
  uint32_t h[5]={0x67452301U,0xEFCDAB89U,0x98BADCFEU,0x10325476U,0xC3D2E1F0U};
  uint64_t bit_length=(uint64_t)length*8U;
  size_t padded=((length+9+63)/64)*64;
  unsigned char *block=(unsigned char*)calloc(padded,1);
  if(!block){memset(digest,0,20);return;}
  memcpy(block,data,length);block[length]=0x80;
  for(int i=0;i<8;i++)block[padded-1-(size_t)i]=(unsigned char)((bit_length>>(8*i))&0xFFU);
  for(size_t offset=0;offset<padded;offset+=64){
    uint32_t w[80];
    for(int i=0;i<16;i++){
      const unsigned char *p=block+offset+(size_t)i*4;
      w[i]=((uint32_t)p[0]<<24)|((uint32_t)p[1]<<16)|((uint32_t)p[2]<<8)|(uint32_t)p[3];
    }
    for(int i=16;i<80;i++){
      uint32_t x=w[i-3]^w[i-8]^w[i-14]^w[i-16];
      w[i]=(x<<1)|(x>>31);
    }
    uint32_t a=h[0],b=h[1],c=h[2],d=h[3],e=h[4];
    for(int i=0;i<80;i++){
      uint32_t f,k;
      if(i<20){f=(b&c)|((~b)&d);k=0x5A827999U;}
      else if(i<40){f=b^c^d;k=0x6ED9EBA1U;}
      else if(i<60){f=(b&c)|(b&d)|(c&d);k=0x8F1BBCDCU;}
      else{f=b^c^d;k=0xCA62C1D6U;}
      uint32_t temp=((a<<5)|(a>>27))+f+e+k+w[i];
      e=d;d=c;c=(b<<30)|(b>>2);b=a;a=temp;
    }
    h[0]+=a;h[1]+=b;h[2]+=c;h[3]+=d;h[4]+=e;
  }
  free(block);
  for(int i=0;i<5;i++){
    digest[i*4]=(unsigned char)((h[i]>>24)&0xFFU);
    digest[i*4+1]=(unsigned char)((h[i]>>16)&0xFFU);
    digest[i*4+2]=(unsigned char)((h[i]>>8)&0xFFU);
    digest[i*4+3]=(unsigned char)(h[i]&0xFFU);
  }
}
static char *swpl_ws_accept_value(const char *key){
  static const char guid[]="258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
  size_t key_len=strlen(key);size_t total=key_len+sizeof(guid)-1;
  char *joined=(char*)malloc(total+1);
  if(!joined)return NULL;
  memcpy(joined,key,key_len);memcpy(joined+key_len,guid,sizeof(guid));
  unsigned char digest[20];swpl_ws_sha1((const unsigned char*)joined,total,digest);
  free(joined);
  return swpl_ws_base64(digest,sizeof(digest));
}
int64_t swpl_ws_accept_key_id(int64_t key_id){
  const char *key=swpl_string_lookup(key_id);
  if(!key){swpl_exception_raise_named("ValueError","WebSocket key must be a valid string");return -1;}
  char *accept=swpl_ws_accept_value(key);
  if(!accept){swpl_exception_raise_named("MemoryError","unable to compute WebSocket accept key");return -1;}
  return swpl_string_store_owned(accept);
}
static int64_t swpl_ws_register(int64_t tcp_id,int is_client){
  if(next_ws_id<=0||next_ws_id==INT64_MAX){swpl_exception_raise_named("OverflowError","WebSocket handle identifier space exhausted");return -1;}
  SwplWsHandle *h=(SwplWsHandle*)calloc(1,sizeof(*h));
  if(!h){swpl_exception_raise_named("MemoryError","unable to allocate WebSocket handle");return -1;}
  h->id=next_ws_id++;h->tcp_id=tcp_id;h->is_client=is_client;h->close_code=1005;
  h->next=swpl_ws_handles;swpl_ws_handles=h;return h->id;
}
static void swpl_ws_free_buffers(SwplWsHandle *h){
  free(h->inbuf);h->inbuf=NULL;h->in_len=h->in_cap=0;
  free(h->msg);h->msg=NULL;h->msg_len=h->msg_cap=0;h->has_msg=0;
  free(h->frag);h->frag=NULL;h->frag_len=h->frag_cap=0;h->frag_opcode=0;
}
static int swpl_ws_send_all(SwplWsHandle *h,const unsigned char *buffer,size_t length){
  SwplTcpHandle *tcp=swpl_tcp_lookup(h->tcp_id);
  if(!tcp||tcp->socket==SWPL_INVALID_SOCKET)return 0;
  size_t sent=0;
  while(sent<length){
    int64_t chunk=swpl_transport_send(tcp,buffer+sent,length-sent);
    if(chunk<=0)return 0;
    sent+=(size_t)chunk;
  }
  return 1;
}
static int swpl_ws_send_frame(SwplWsHandle *h,int opcode,const unsigned char *payload,size_t length){
  if(h->closed)return 0;
  int masked=h->is_client;
  size_t header_cap=2+8+4;
  unsigned char *frame=(unsigned char*)malloc(header_cap+length);
  if(!frame)return 0;
  size_t at=0;
  frame[at++]=(unsigned char)(0x80|(opcode&0x0F));
  unsigned char length_byte;
  if(length<126)length_byte=(unsigned char)length;
  else if(length<65536)length_byte=126;
  else length_byte=127;
  frame[at++]=(unsigned char)(length_byte|(masked?0x80:0));
  if(length_byte==126){frame[at++]=(unsigned char)((length>>8)&0xFFU);frame[at++]=(unsigned char)(length&0xFFU);}
  else if(length_byte==127){
    for(int i=7;i>=0;i--)frame[at++]=(unsigned char)(((uint64_t)length>>(8*i))&0xFFU);
  }
  unsigned char mask[4]={0,0,0,0};
  if(masked){
    swpl_ws_random_bytes(mask,sizeof(mask));
    memcpy(frame+at,mask,sizeof(mask));at+=sizeof(mask);
  }
  if(length)memcpy(frame+at,payload,length);
  if(masked)for(size_t i=0;i<length;i++)frame[at+i]=(unsigned char)(frame[at+i]^mask[i%4]);
  int ok=swpl_ws_send_all(h,frame,at+length);
  free(frame);
  return ok;
}
static int swpl_ws_wait_readable(SwplWsHandle *h,int64_t timeout_ms){
  SwplTcpHandle *tcp=swpl_tcp_lookup(h->tcp_id);
  if(!tcp||tcp->socket==SWPL_INVALID_SOCKET)return -1;
#if defined(SWPL_WITH_OPENSSL)
  if(tcp->tls_session&&SSL_pending(tcp->tls_session)>0)return 1;
#endif
#if defined(_WIN32)
  fd_set readable;FD_ZERO(&readable);FD_SET(tcp->socket,&readable);
  struct timeval value={(long)(timeout_ms/1000),(long)((timeout_ms%1000)*1000)};
  int ready=select(0,&readable,NULL,NULL,timeout_ms<0?NULL:&value);
#else
  fd_set readable;FD_ZERO(&readable);FD_SET(tcp->socket,&readable);
  struct timeval value={(time_t)(timeout_ms/1000),(suseconds_t)((timeout_ms%1000)*1000)};
  int ready=select((int)tcp->socket+1,&readable,NULL,NULL,timeout_ms<0?NULL:&value);
#endif
  if(ready>0)return 1;
  if(ready==0)return 0;
  return -1;
}
static int swpl_ws_fill(SwplWsHandle *h){
  SwplTcpHandle *tcp=swpl_tcp_lookup(h->tcp_id);
  if(!tcp||tcp->socket==SWPL_INVALID_SOCKET)return -1;
  unsigned char chunk[16384];
  int64_t received=swpl_transport_recv(tcp,chunk,sizeof(chunk));
  if(received<0)return -1;
  if(received==0)return -2;
  if(!swpl_ws_append(&h->inbuf,&h->in_len,&h->in_cap,chunk,(size_t)received)){
    swpl_exception_raise_named("MemoryError","unable to buffer WebSocket data");return -1;
  }
  return 1;
}
static int swpl_ws_consume(SwplWsHandle *h,size_t count){
  if(count>=h->in_len){h->in_len=0;if(h->inbuf)h->inbuf[0]=0;return 1;}
  memmove(h->inbuf,h->inbuf+count,h->in_len-count);
  h->in_len-=count;h->inbuf[h->in_len]=0;return 1;
}
static int64_t swpl_ws_now_ms(void){
  struct timespec now;
  if(clock_gettime(CLOCK_MONOTONIC,&now)!=0)return 0;
  return (int64_t)now.tv_sec*1000+(int64_t)(now.tv_nsec/1000000);
}
static void swpl_ws_mark_closed(SwplWsHandle *h){
  if(h->closed)return;
  h->closed=1;
  if(h->tcp_id>=0){
    int64_t tcp_id=h->tcp_id;h->tcp_id=-1;
    (void)swpl_tcp_close(tcp_id);
  }
}
int64_t swpl_ws_poll(int64_t ws,int64_t timeout_ms){
  SwplWsHandle *h=swpl_ws_require(ws);if(!h)return -1;
  if(timeout_ms<0){swpl_exception_raise_named("ValueError","WebSocket poll timeout must be non-negative milliseconds");return -1;}
  if(h->has_msg)return h->msg_opcode;
  if(h->closed)return -1;
  int64_t deadline=timeout_ms>0?swpl_ws_now_ms()+timeout_ms:-1;
  for(;;){
    if(h->in_len>=2){
      int fin=(h->inbuf[0]&0x80)!=0;
      int opcode=h->inbuf[0]&0x0F;
      int masked=(h->inbuf[1]&0x80)!=0;
      uint64_t payload_len=h->inbuf[1]&0x7F;
      size_t header=2;
      if(payload_len==126){
        if(h->in_len<4)goto need_more;
        payload_len=((uint64_t)h->inbuf[2]<<8)|(uint64_t)h->inbuf[3];header=4;
      }else if(payload_len==127){
        if(h->in_len<10)goto need_more;
        payload_len=0;
        for(int i=0;i<8;i++)payload_len=(payload_len<<8)|(uint64_t)h->inbuf[2+i];
        header=10;
      }
      if(masked)header+=4;
      if(payload_len>(uint64_t)256*1024*1024){
        h->close_code=1009;swpl_ws_mark_closed(h);return -1;
      }
      if(h->in_len>=header+(size_t)payload_len){
        unsigned char *payload=(unsigned char*)malloc(payload_len?payload_len:1);
        if(!payload){swpl_exception_raise_named("MemoryError","unable to allocate WebSocket payload");return -1;}
        const unsigned char *mask=h->inbuf+header-4;
        const unsigned char *source=h->inbuf+header;
        for(uint64_t i=0;i<payload_len;i++){
          unsigned char byte=source[i];
          if(masked)byte=(unsigned char)(byte^mask[i%4]);
          payload[i]=byte;
        }
        swpl_ws_consume(h,header+(size_t)payload_len);
        if(opcode==9){
          (void)swpl_ws_send_frame(h,10,payload,(size_t)payload_len);
          free(payload);continue;
        }
        if(opcode==10){
          free(h->msg);h->msg=payload;h->msg_len=(size_t)payload_len;h->msg_cap=payload_len?payload_len:1;
          h->msg_opcode=10;h->has_msg=1;return 10;
        }
        if(opcode==8){
          if(payload_len>=2)h->close_code=((int)payload[0]<<8)|(int)payload[1];
          else h->close_code=1005;
          (void)swpl_ws_send_frame(h,8,payload,(size_t)payload_len);
          free(h->msg);h->msg=payload;h->msg_len=(size_t)payload_len;h->msg_cap=payload_len?payload_len:1;
          h->msg_opcode=8;h->has_msg=1;
          swpl_ws_mark_closed(h);
          return 8;
        }
        if(opcode==0){
          if(h->frag_opcode==0){
            free(payload);
            h->close_code=1002;swpl_ws_mark_closed(h);return -1;
          }
          if(!swpl_ws_append(&h->frag,&h->frag_len,&h->frag_cap,payload,(size_t)payload_len)){
            free(payload);swpl_exception_raise_named("MemoryError","unable to buffer fragmented WebSocket message");return -1;
          }
          free(payload);
          if(!fin)continue;
          free(h->msg);h->msg=h->frag;h->msg_len=h->frag_len;h->msg_cap=h->frag_cap;
          h->frag=NULL;h->frag_len=h->frag_cap=0;
          h->msg_opcode=h->frag_opcode;h->frag_opcode=0;h->has_msg=1;
          return h->msg_opcode;
        }
        if(opcode==1||opcode==2){
          if(!fin){
            free(h->frag);h->frag=payload;h->frag_len=(size_t)payload_len;h->frag_cap=payload_len?payload_len:1;h->frag_opcode=opcode;
            continue;
          }
          free(h->msg);h->msg=payload;h->msg_len=(size_t)payload_len;h->msg_cap=payload_len?payload_len:1;
          h->msg_opcode=opcode;h->has_msg=1;return opcode;
        }
        free(payload);
        h->close_code=1002;swpl_ws_mark_closed(h);return -1;
      }
    }
    need_more:
    {
      int64_t remaining=-1;
      if(deadline>=0){
        remaining=deadline-swpl_ws_now_ms();
        if(remaining<=0)return 0;
      }
      int ready=swpl_ws_wait_readable(h,remaining);
      if(ready==0)return 0;
      if(ready<0){swpl_ws_mark_closed(h);return -1;}
      int filled=swpl_ws_fill(h);
      if(filled==-2){h->close_code=1006;swpl_ws_mark_closed(h);return -1;}
      if(filled<0){h->close_code=1006;swpl_ws_mark_closed(h);return -1;}
    }
  }
}
static int64_t swpl_ws_send_payload(int64_t ws,int opcode,const unsigned char *payload,size_t length){
  SwplWsHandle *h=swpl_ws_require(ws);if(!h)return 0;
  if(h->closed){swpl_exception_raise_named("ValueError","WebSocket is closed");return 0;}
  if(!swpl_ws_send_frame(h,opcode,payload,length)){
    swpl_exception_raise_named("OSError","WebSocket send failed");return 0;
  }
  return 1;
}
int64_t swpl_ws_send_text(int64_t ws,int64_t text_id){
  const char *text=swpl_string_lookup(text_id);
  if(!text){swpl_exception_raise_named("ValueError","WebSocket send expects a valid string");return 0;}
  return swpl_ws_send_payload(ws,1,(const unsigned char*)text,strlen(text));
}
static int swpl_ws_list_payload(void *bytes_value,unsigned char **out,size_t *length){
  SwplNativeList *bytes=swpl_find_native_list(bytes_value);
  if(!bytes){swpl_exception_raise_named("TypeError","WebSocket payload expects a byte list");return 0;}
  if(bytes->len>(size_t)INT_MAX){swpl_exception_raise_named("OverflowError","WebSocket payload exceeds platform limit");return 0;}
  unsigned char *buffer=(unsigned char*)malloc(bytes->len?bytes->len:1);
  if(!buffer){swpl_exception_raise_named("MemoryError","unable to allocate WebSocket payload");return 0;}
  for(size_t i=0;i<bytes->len;i++){
    if(bytes->items[i]<0||bytes->items[i]>255){free(buffer);swpl_exception_raise_named("ValueError","byte values must be between 0 and 255");return 0;}
    buffer[i]=(unsigned char)bytes->items[i];
  }
  *out=buffer;*length=bytes->len;return 1;
}
int64_t swpl_ws_send_bytes(int64_t ws,void *bytes){
  unsigned char *payload=NULL;size_t length=0;
  if(!swpl_ws_list_payload(bytes,&payload,&length))return 0;
  int64_t ok=swpl_ws_send_payload(ws,2,payload,length);free(payload);return ok;
}
int64_t swpl_ws_send_ping(int64_t ws,void *bytes){
  unsigned char *payload=NULL;size_t length=0;
  if(!swpl_ws_list_payload(bytes,&payload,&length))return 0;
  if(length>125){free(payload);swpl_exception_raise_named("ValueError","WebSocket ping payload exceeds 125 bytes");return 0;}
  int64_t ok=swpl_ws_send_payload(ws,9,payload,length);free(payload);return ok;
}
int64_t swpl_ws_send_pong(int64_t ws,void *bytes){
  unsigned char *payload=NULL;size_t length=0;
  if(!swpl_ws_list_payload(bytes,&payload,&length))return 0;
  if(length>125){free(payload);swpl_exception_raise_named("ValueError","WebSocket pong payload exceeds 125 bytes");return 0;}
  int64_t ok=swpl_ws_send_payload(ws,10,payload,length);free(payload);return ok;
}
int64_t swpl_ws_recv_text(int64_t ws){
  SwplWsHandle *h=swpl_ws_require(ws);if(!h)return -1;
  char *copy=(char*)malloc(h->msg_len+1);
  if(!copy){swpl_exception_raise_named("MemoryError","unable to copy WebSocket message");return -1;}
  if(h->msg_len)memcpy(copy,h->msg,h->msg_len);
  copy[h->msg_len]='\0';
  h->has_msg=0;h->msg_len=0;h->msg_opcode=0;
  return swpl_string_store_owned(copy);
}
void *swpl_ws_recv_bytes(int64_t ws){
  SwplWsHandle *h=swpl_ws_require(ws);if(!h)return NULL;
  SwplNativeList *result=(SwplNativeList*)swpl_list_new();
  if(!result)return NULL;
  for(size_t i=0;i<h->msg_len;i++)swpl_list_push(result,(int64_t)h->msg[i]);
  h->has_msg=0;h->msg_len=0;h->msg_opcode=0;
  return result;
}
int64_t swpl_ws_close_ids(int64_t ws,int64_t code,int64_t reason_id){
  SwplWsHandle *h=swpl_ws_require(ws);if(!h)return 0;
  const char *reason=swpl_string_lookup(reason_id);
  if(!reason){swpl_exception_raise_named("ValueError","WebSocket close reason must be a valid string");return 0;}
  if(h->closed)return 1;
  if(code<1000||code>4999){
    if(code!=1005&&code!=1006&&code!=1015){swpl_exception_raise_named("ValueError","WebSocket close code must be between 1000 and 4999");return 0;}
  }
  size_t reason_len=strlen(reason);
  if(reason_len>123)reason_len=123;
  unsigned char payload[125];
  payload[0]=(unsigned char)((code>>8)&0xFF);payload[1]=(unsigned char)(code&0xFF);
  memcpy(payload+2,reason,reason_len);
  (void)swpl_ws_send_frame(h,8,payload,2+reason_len);
  h->close_code=(int)code;
  swpl_ws_mark_closed(h);
  swpl_ws_free_buffers(h);
  return 1;
}
int64_t swpl_ws_is_closed(int64_t ws){
  SwplWsHandle *h=swpl_ws_require(ws);if(!h)return 1;
  return h->closed?1:0;
}
int64_t swpl_ws_last_close_code(int64_t ws){
  SwplWsHandle *h=swpl_ws_require(ws);if(!h)return -1;
  return h->close_code;
}
static int swpl_ws_header_end(const unsigned char *buffer,size_t length,size_t *at,size_t *width){
  for(size_t i=0;i+4<=length;i++){
    if(buffer[i]=='\r'&&buffer[i+1]=='\n'&&buffer[i+2]=='\r'&&buffer[i+3]=='\n'){*at=i;*width=4;return 1;}
  }
  for(size_t i=0;i+2<=length;i++){
    if(buffer[i]=='\n'&&buffer[i+1]=='\n'){*at=i;*width=2;return 1;}
  }
  return 0;
}
static int swpl_ws_read_headers(SwplWsHandle *h){
  size_t at=0,width=0;
  while(!swpl_ws_header_end(h->inbuf?h->inbuf:(const unsigned char*)"",h->in_len,&at,&width)){
    if(h->in_len>65536)return 0;
    if(swpl_ws_fill(h)<=0)return 0;
  }
  return 1;
}
static int swpl_ws_name_matches(const unsigned char *line,size_t length,const char *name){
  size_t name_len=strlen(name);
  if(length<name_len+1)return 0;
  for(size_t i=0;i<name_len;i++){
    char left=(char)line[i];char right=name[i];
    if(left>='A'&&left<='Z')left=(char)(left-'A'+'a');
    if(right>='A'&&right<='Z')right=(char)(right-'A'+'a');
    if(left!=right)return 0;
  }
  return line[name_len]==':';
}
static char *swpl_ws_header_value(const unsigned char *buffer,size_t length,const char *name){
  size_t start=0;
  while(start<length){
    size_t end=start;
    while(end<length&&buffer[end]!='\n')end++;
    size_t line_end=end;
    if(line_end>start&&buffer[line_end-1]=='\r')line_end--;
    if(line_end>start&&swpl_ws_name_matches(buffer+start,line_end-start,name)){
      size_t value_at=start+strlen(name)+1;
      while(value_at<line_end&&(buffer[value_at]==' '||buffer[value_at]=='\t'))value_at++;
      size_t count=line_end-value_at;
      while(count>0&&(buffer[value_at+count-1]==' '||buffer[value_at+count-1]=='\t'))count--;
      char *value=(char*)malloc(count+1);
      if(!value)return NULL;
      memcpy(value,buffer+value_at,count);value[count]='\0';return value;
    }
    start=end+1;
  }
  return NULL;
}
static int swpl_ws_status_is(unsigned char *buffer,size_t length,int wanted){
  size_t i=0;
  while(i<length&&buffer[i]!=' '&&buffer[i]!='\n')i++;
  if(i>=length)return 0;
  i++;
  int value=0;int digits=0;
  while(i<length&&buffer[i]>='0'&&buffer[i]<='9'&&digits<3){value=value*10+(buffer[i]-'0');i++;digits++;}
  return digits==3&&value==wanted;
}
int64_t swpl_ws_connect_ids(int64_t url_id,int64_t headers_id,int64_t timeout_ms,int64_t ca_id){
  const char *url=swpl_string_lookup(url_id);
  const char *extra=swpl_string_lookup(headers_id);
  const char *ca_file=swpl_string_lookup(ca_id);
  if(!url||!extra||!ca_file){swpl_exception_raise_named("ValueError","WebSocket connect expects valid string arguments");return -1;}
  if(timeout_ms<0){swpl_exception_raise_named("ValueError","WebSocket connect timeout must be non-negative milliseconds");return -1;}
  const char *scheme_end=strstr(url,"://");
  if(!scheme_end){swpl_exception_raise_named("ValueError","WebSocket URL must start with ws:// or wss://");return -1;}
  size_t scheme_len=(size_t)(scheme_end-url);
  int secure=0;int default_port=80;
  if(scheme_len==2&&memcmp(url,"ws",2)==0){secure=0;default_port=80;}
  else if(scheme_len==3&&memcmp(url,"wss",3)==0){secure=1;default_port=443;}
  else if(scheme_len==4&&memcmp(url,"http",4)==0){secure=0;default_port=80;}
  else if(scheme_len==5&&memcmp(url,"https",5)==0){secure=1;default_port=443;}
  else{swpl_exception_raise_named("ValueError","WebSocket URL must start with ws:// or wss://");return -1;}
  const char *authority=scheme_end+3;
  const char *path=strchr(authority,'/');
  size_t authority_len=path?(size_t)(path-authority):strlen(authority);
  if(authority_len==0){swpl_exception_raise_named("ValueError","WebSocket URL is missing a host");return -1;}
  char *hostport=(char*)malloc(authority_len+1);
  if(!hostport){swpl_exception_raise_named("MemoryError","unable to allocate WebSocket host");return -1;}
  memcpy(hostport,authority,authority_len);hostport[authority_len]='\0';
  char *host=NULL;int64_t port=default_port;char *host_header=NULL;
  if(hostport[0]=='['){
    char *close_bracket=strchr(hostport,']');
    if(!close_bracket){free(hostport);swpl_exception_raise_named("ValueError","WebSocket URL has an invalid IPv6 host");return -1;}
    size_t inner=(size_t)(close_bracket-(hostport+1));
    host=(char*)malloc(inner+1);memcpy(host,hostport+1,inner);host[inner]='\0';
    if(close_bracket[1]==':')port=strtoll(close_bracket+2,NULL,10);
    host_header=hostport;
  }else{
    char *colon=strchr(hostport,':');
    if(colon){port=strtoll(colon+1,NULL,10);*colon='\0';}
    host=hostport;host_header=hostport;
  }
  if(port<0||port>65535){free(hostport);if(host!=hostport)free(host);swpl_exception_raise_named("ValueError","WebSocket port must be between 0 and 65535");return -1;}
  char *host_owned=(char*)malloc(strlen(host)+1);memcpy(host_owned,host,strlen(host)+1);
  if(host!=hostport)free(host);
  char *host_header_owned=(char*)malloc(strlen(host_header)+1);memcpy(host_header_owned,host_header,strlen(host_header)+1);
  free(hostport);
  const char *request_path=path?path:"/";
  int64_t host_id=swpl_string_store_owned(host_owned);
  int64_t tcp_id=-1;
  if(secure)tcp_id=swpl_tls_connect_ids(host_id,port,ca_id,timeout_ms);
  else tcp_id=swpl_tcp_connect_timeout_ids(host_id,port,timeout_ms);
  if(tcp_id<0){free(host_header_owned);return -1;}
  int64_t ws=swpl_ws_register(tcp_id,1);
  if(ws<0){free(host_header_owned);return -1;}
  SwplWsHandle *h=swpl_ws_lookup(ws);
  if(timeout_ms>0)(void)swpl_tcp_set_timeout(tcp_id,timeout_ms,timeout_ms);
  unsigned char key_bytes[16];swpl_ws_random_bytes(key_bytes,sizeof(key_bytes));
  char *key=swpl_ws_base64(key_bytes,sizeof(key_bytes));
  char *expected=key?swpl_ws_accept_value(key):NULL;
  size_t capacity=strlen(request_path)+strlen(host_header_owned)+strlen(extra)+strlen(key?key:"")+512;
  char *request=(char*)malloc(capacity);
  if(!key||!expected||!request){
    free(key);free(expected);free(request);free(host_header_owned);
    swpl_exception_raise_named("MemoryError","unable to build WebSocket handshake");
    swpl_ws_mark_closed(h);return -1;
  }
  int written=snprintf(request,capacity,
    "GET %s HTTP/1.1\r\nHost: %s\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: %s\r\nSec-WebSocket-Version: 13\r\n",
    request_path,host_header_owned,key);
  size_t used=written>0?(size_t)written:0;
  const char *cursor=extra;
  while(*cursor){
    const char *line_end=strchr(cursor,'\n');
    size_t line_len=line_end?(size_t)(line_end-cursor):strlen(cursor);
    while(line_len>0&&cursor[line_len-1]=='\r')line_len--;
    if(line_len>0&&used+line_len+3<capacity){
      memcpy(request+used,cursor,line_len);used+=line_len;
      request[used++]='\r';request[used++]='\n';request[used]='\0';
    }
    if(!line_end)break;
    cursor=line_end+1;
  }
  if(used+3<capacity){request[used++]='\r';request[used++]='\n';request[used]='\0';}
  int sent=swpl_ws_send_all(h,(const unsigned char*)request,used);
  free(request);free(host_header_owned);
  if(!sent||!swpl_ws_read_headers(h)){
    free(key);free(expected);
    swpl_exception_raise_named("OSError","WebSocket handshake failed");
    swpl_ws_mark_closed(h);return -1;
  }
  size_t header_at=0,header_width=0;
  (void)swpl_ws_header_end(h->inbuf,h->in_len,&header_at,&header_width);
  int ok=swpl_ws_status_is(h->inbuf,header_at,101);
  char *accept=swpl_ws_header_value(h->inbuf,header_at,"sec-websocket-accept");
  if(!ok||!accept||strcmp(accept,expected)!=0){
    free(accept);free(key);free(expected);
    swpl_exception_raise_named("OSError","WebSocket handshake was rejected by the server");
    swpl_ws_mark_closed(h);return -1;
  }
  free(accept);free(key);free(expected);
  swpl_ws_consume(h,header_at+header_width);
  (void)swpl_tcp_set_timeout(tcp_id,0,0);
  return ws;
}
int64_t swpl_ws_accept(int64_t listener,int64_t timeout_ms){
  if(timeout_ms<0){swpl_exception_raise_named("ValueError","WebSocket accept timeout must be non-negative milliseconds");return -1;}
  SwplTcpHandle *listener_handle=swpl_tcp_require(listener);if(!listener_handle)return -1;
  if(timeout_ms>0)(void)swpl_tcp_set_timeout(listener,timeout_ms,timeout_ms);
  int64_t tcp_id=swpl_tcp_accept(listener);
  if(timeout_ms>0)(void)swpl_tcp_set_timeout(listener,0,0);
  if(tcp_id<0){
    swpl_exception_clear();
    return -1;
  }
  int64_t ws=swpl_ws_register(tcp_id,0);
  if(ws<0)return -1;
  SwplWsHandle *h=swpl_ws_lookup(ws);
  if(timeout_ms>0)(void)swpl_tcp_set_timeout(tcp_id,timeout_ms,timeout_ms);
  if(!swpl_ws_read_headers(h)){
    const char *bad="HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    (void)swpl_ws_send_all(h,(const unsigned char*)bad,strlen(bad));
    swpl_exception_raise_named("OSError","WebSocket handshake timed out or was incomplete");
    swpl_ws_mark_closed(h);return -1;
  }
  size_t header_at=0,header_width=0;
  (void)swpl_ws_header_end(h->inbuf,h->in_len,&header_at,&header_width);
  char *key=swpl_ws_header_value(h->inbuf,header_at,"sec-websocket-key");
  if(!key){
    const char *bad="HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    (void)swpl_ws_send_all(h,(const unsigned char*)bad,strlen(bad));
    swpl_exception_raise_named("ValueError","WebSocket handshake is missing Sec-WebSocket-Key");
    swpl_ws_mark_closed(h);return -1;
  }
  char *accept=swpl_ws_accept_value(key);
  char *protocol=swpl_ws_header_value(h->inbuf,header_at,"sec-websocket-protocol");
  char *chosen_protocol=NULL;
  if(protocol){
    char *comma=strchr(protocol,',');
    if(comma)*comma='\0';
    char *trimmed=protocol;
    while(*trimmed==' '||*trimmed=='\t')trimmed++;
    size_t count=strlen(trimmed);
    while(count>0&&(trimmed[count-1]==' '||trimmed[count-1]=='\t'))trimmed[--count]='\0';
    if(count>0)chosen_protocol=trimmed;
  }
  char response[1024];
  int written;
  if(chosen_protocol){
    written=snprintf(response,sizeof(response),
      "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: %s\r\nSec-WebSocket-Protocol: %s\r\n\r\n",
      accept?accept:"",chosen_protocol);
  }else{
    written=snprintf(response,sizeof(response),
      "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: %s\r\n\r\n",
      accept?accept:"");
  }
  int sent=written>0&&swpl_ws_send_all(h,(const unsigned char*)response,(size_t)written);
  free(key);free(accept);free(protocol);
  if(!sent){
    swpl_exception_raise_named("OSError","WebSocket handshake response failed");
    swpl_ws_mark_closed(h);return -1;
  }
  swpl_ws_consume(h,header_at+header_width);
  (void)swpl_tcp_set_timeout(tcp_id,0,0);
  return ws;
}
int64_t swpl_udp_bind_ids(int64_t host_id,int64_t port){
  const char*host=swpl_string_lookup(host_id);
  if(!host){swpl_exception_raise_named("ValueError","UDP host must be a valid string");return -1;}
  if(port<0||port>65535){swpl_exception_raise_named("ValueError","UDP port must be between 0 and 65535");return -1;}
  if(!swpl_tcp_initialize())return -1;
  char service[6];(void)snprintf(service,sizeof(service),"%u",(unsigned)port);
  struct addrinfo hints;memset(&hints,0,sizeof(hints));hints.ai_family=AF_UNSPEC;hints.ai_socktype=SOCK_DGRAM;hints.ai_protocol=IPPROTO_UDP;hints.ai_flags=AI_PASSIVE;
  struct addrinfo*addresses=NULL;
  if(getaddrinfo(host[0]?host:NULL,service,&hints,&addresses)!=0){swpl_exception_raise_named("OSError","unable to resolve UDP bind address");return -1;}
  SwplSocket bound=SWPL_INVALID_SOCKET;
  for(struct addrinfo*address=addresses;address;address=address->ai_next){
    SwplSocket candidate=socket(address->ai_family,address->ai_socktype,address->ai_protocol);
    if(candidate==SWPL_INVALID_SOCKET)continue;
    if(bind(candidate,address->ai_addr,(int)address->ai_addrlen)==0){bound=candidate;break;}
#if defined(_WIN32)
    closesocket(candidate);
#else
    close(candidate);
#endif
  }
  freeaddrinfo(addresses);
  if(bound==SWPL_INVALID_SOCKET){swpl_exception_raise_named("OSError","unable to bind UDP socket");return -1;}
  return swpl_tcp_register(bound);
}
int64_t swpl_udp_send_to(int64_t id,int64_t host_id,int64_t port,void*bytes_value){
  SwplTcpHandle*handle=swpl_tcp_require(id);if(!handle)return -1;
  const char*host=swpl_string_lookup(host_id);SwplNativeList*bytes=swpl_find_native_list(bytes_value);
  if(!host||!bytes){swpl_exception_raise_named("TypeError","UDP send expects a host and byte list");return -1;}
  if(port<1||port>65535){swpl_exception_raise_named("ValueError","UDP destination port must be between 1 and 65535");return -1;}
  if(bytes->len>(size_t)INT_MAX){swpl_exception_raise_named("OverflowError","UDP datagram exceeds platform limit");return -1;}
  char service[6];(void)snprintf(service,sizeof(service),"%u",(unsigned)port);
  struct addrinfo hints;memset(&hints,0,sizeof(hints));hints.ai_family=AF_UNSPEC;hints.ai_socktype=SOCK_DGRAM;hints.ai_protocol=IPPROTO_UDP;
  struct addrinfo*addresses=NULL;
  if(getaddrinfo(host,service,&hints,&addresses)!=0){swpl_exception_raise_named("OSError","unable to resolve UDP destination");return -1;}
  unsigned char*buffer=(unsigned char*)malloc(bytes->len?bytes->len:1);
  if(!buffer){freeaddrinfo(addresses);swpl_exception_raise_named("MemoryError","unable to allocate UDP datagram");return -1;}
  for(size_t i=0;i<bytes->len;i++){
    if(bytes->items[i]<0||bytes->items[i]>255){free(buffer);freeaddrinfo(addresses);swpl_exception_raise_named("ValueError","byte values must be between 0 and 255");return -1;}
    buffer[i]=(unsigned char)bytes->items[i];
  }
  int64_t sent=-1;
  for(struct addrinfo*address=addresses;address;address=address->ai_next){
#if defined(_WIN32)
    int status=sendto(handle->socket,(const char*)buffer,(int)bytes->len,0,address->ai_addr,(int)address->ai_addrlen);
#else
    ssize_t status=sendto(handle->socket,buffer,bytes->len,0,address->ai_addr,(socklen_t)address->ai_addrlen);
#endif
    if(status>=0){sent=(int64_t)status;break;}
  }
  free(buffer);freeaddrinfo(addresses);
  if(sent<0)swpl_exception_raise_named("OSError","UDP send failed");
  return sent;
}
void*swpl_udp_recv_from(int64_t id,int64_t count){
  SwplTcpHandle*handle=swpl_tcp_require(id);if(!handle)return NULL;
  if(count<0||(uint64_t)count>(uint64_t)INT_MAX){swpl_exception_raise_named("ValueError","UDP receive size must fit the platform limit");return NULL;}
  size_t capacity=(size_t)count;unsigned char*buffer=(unsigned char*)malloc(capacity?capacity:1);
  if(!buffer){swpl_exception_raise_named("MemoryError","unable to allocate UDP receive buffer");return NULL;}
  struct sockaddr_storage peer;
#if defined(_WIN32)
  int peer_length=(int)sizeof(peer);
  int received=recvfrom(handle->socket,(char*)buffer,(int)capacity,0,(struct sockaddr*)&peer,&peer_length);
#else
  socklen_t peer_length=(socklen_t)sizeof(peer);
  ssize_t received=recvfrom(handle->socket,buffer,capacity,0,(struct sockaddr*)&peer,&peer_length);
#endif
  if(received<0){free(buffer);swpl_exception_raise_named("OSError","UDP receive failed");return NULL;}
  char service[16];
  if(getnameinfo((struct sockaddr*)&peer,peer_length,handle->peer_host,sizeof(handle->peer_host),service,sizeof(service),NI_NUMERICHOST|NI_NUMERICSERV)!=0){
    free(buffer);swpl_exception_raise_named("OSError","unable to read UDP peer address");return NULL;
  }
  char*end=NULL;long peer_port=strtol(service,&end,10);
  if(!end||*end||peer_port<0||peer_port>65535){free(buffer);swpl_exception_raise_named("OSError","invalid UDP peer port");return NULL;}
  handle->peer_port=(int64_t)peer_port;
  SwplNativeList*result=(SwplNativeList*)swpl_list_new();
  if(!result){free(buffer);return NULL;}
  for(int64_t i=0;i<(int64_t)received;i++)swpl_list_push(result,(int64_t)buffer[i]);
  free(buffer);return result;
}
int64_t swpl_udp_peer_host_id(int64_t id){
  SwplTcpHandle*handle=swpl_tcp_require(id);if(!handle)return -1;
  if(!handle->peer_host[0]){swpl_exception_raise_named("ValueError","UDP socket has not received a datagram");return -1;}
  size_t length=strlen(handle->peer_host);char*copy=(char*)malloc(length+1);
  if(!copy){swpl_exception_raise_named("MemoryError","unable to copy UDP peer address");return -1;}
  memcpy(copy,handle->peer_host,length+1);return swpl_string_store_owned(copy);
}
int64_t swpl_udp_peer_port(int64_t id){
  SwplTcpHandle*handle=swpl_tcp_require(id);if(!handle)return -1;
  if(!handle->peer_host[0]){swpl_exception_raise_named("ValueError","UDP socket has not received a datagram");return -1;}
  return handle->peer_port;
}
static int swpl_http_token_valid(const char*method){
  if(!method||!*method)return 0;
  for(const unsigned char*p=(const unsigned char*)method;*p;p++){
    if(!((*p>='A'&&*p<='Z')||(*p>='a'&&*p<='z')||(*p>='0'&&*p<='9')||
         strchr("!#$%&'*+-.^_`|~",*p)))return 0;
  }
  return 1;
}
static int swpl_http_parse_url(const char*url,char*host,size_t host_cap,char*authority,size_t authority_cap,
                              char*path,size_t path_cap,int64_t*port,int*secure){
  const char*separator=strstr(url,"://");
  if(!separator)return 0;
  size_t scheme_length=(size_t)(separator-url);
  if(scheme_length==4&&memcmp(url,"http",4)==0){*secure=0;*port=80;}
  else if(scheme_length==5&&memcmp(url,"https",5)==0){*secure=1;*port=443;}
  else return 0;
  const char*start=separator+3;
  const char*end=strpbrk(start,"/?#");if(!end)end=start+strlen(start);
  size_t authority_length=(size_t)(end-start);
  if(!authority_length||authority_length>=authority_cap||memchr(start,'@',authority_length)||
     memchr(start,'\r',authority_length)||memchr(start,'\n',authority_length))return 0;
  memcpy(authority,start,authority_length);authority[authority_length]='\0';
  const char*host_start=start,*host_end=end,*port_start=NULL;
  if(*host_start=='['){
    host_start++;
    host_end=memchr(host_start,']',(size_t)(end-host_start));
    if(!host_end)return 0;
    if(host_end+1<end){if(host_end[1]!=':')return 0;port_start=host_end+2;}
  }else{
    const char*colon=memchr(start,':',authority_length);
    if(colon){
      if(memchr(colon+1,':',(size_t)(end-colon-1)))return 0;
      host_end=colon;port_start=colon+1;
    }
  }
  size_t host_length=(size_t)(host_end-host_start);
  if(!host_length||host_length>=host_cap)return 0;
  memcpy(host,host_start,host_length);host[host_length]='\0';
  if(port_start){
    if(port_start>=end)return 0;
    int64_t parsed=0;
    for(const char*p=port_start;p<end;p++){
      if(*p<'0'||*p>'9')return 0;
      int digit=*p-'0';if(parsed>(65535-digit)/10)return 0;
      parsed=parsed*10+digit;
    }
    if(parsed<1)return 0;
    *port=parsed;
  }
  const char*fragment=strchr(end,'#');
  size_t path_length=fragment?(size_t)(fragment-end):strlen(end);
  if(path_length==0){if(path_cap<2)return 0;path[0]='/';path[1]='\0';return 1;}
  if(end[0]=='?'){
    if(path_length+1>=path_cap)return 0;
    path[0]='/';memcpy(path+1,end,path_length);path[path_length+1]='\0';
  }else{
    if(path_length>=path_cap||end[0]!='/')return 0;
    memcpy(path,end,path_length);path[path_length]='\0';
  }
  if(strchr(path,'\r')||strchr(path,'\n'))return 0;
  return 1;
}
static int swpl_http_send_all(SwplTcpHandle*handle,const unsigned char*data,size_t length){
  size_t sent=0;
  while(sent<length){
    int64_t amount=swpl_transport_send(handle,data+sent,length-sent);
    if(amount<=0)return 0;
    sent+=(size_t)amount;
  }
  return 1;
}
static int swpl_http_has_content_type(const char*headers){
  const char*needle="content-type:";
  size_t n=strlen(needle);
  if(!headers)return 0;
  for(const char*p=headers;*p;p++){
    size_t i=0;
    while(i<n&&p[i]&&tolower((unsigned char)p[i])==needle[i])i++;
    if(i==n)return 1;
  }
  return 0;
}
/* Framing analysis for keep-alive: given the raw bytes buffered so
 * far, report whether one complete response is present, where its
 * framed end is (bytes after it are the next response's head start),
 * and whether the connection may be reused. Reuse requires a framed
 * body (Content-Length or chunked), no `Connection: close`, and not
 * an HTTP/1.0 response without explicit keep-alive. HEAD and
 * 1xx/204/304 responses have no body by definition. */
static void swpl_http_framing(const unsigned char*raw,size_t len,const char*method,size_t*framed_end,int*complete,int*reusable){
  *framed_end=0;*complete=0;*reusable=0;
  size_t header_end=SIZE_MAX;
  for(size_t i=0;i+3<len;i++)if(raw[i]=='\r'&&raw[i+1]=='\n'&&raw[i+2]=='\r'&&raw[i+3]=='\n'){header_end=i;break;}
  if(header_end==SIZE_MAX)return;
  int status=0;int http10=0;
  if(len>=8&&memcmp(raw,"HTTP/1.0",8)==0)http10=1;
  {size_t p=0;while(p<header_end&&raw[p]!=' ')p++;if(p<header_end){p++;while(p<header_end&&raw[p]>='0'&&raw[p]<='9'){status=status*10+(raw[p]-'0');p++;}}}
  int chunked=0,conn_close=0,conn_keepalive=0;long long content_length=-1;
  size_t line_start=0;
  while(line_start<header_end){
    size_t line_end=line_start;
    while(line_end<header_end&&raw[line_end]!='\n')line_end++;
    size_t eff_end=line_end;
    if(eff_end>line_start&&raw[eff_end-1]=='\r')eff_end--;
    size_t colon=line_start;
    while(colon<eff_end&&raw[colon]!=':')colon++;
    if(colon<eff_end){
      size_t name_len=colon-line_start;
      /* case-insensitive header name compare without lower_name table */
      const char*value=(const char*)raw+colon+1;size_t value_len=eff_end-(colon+1);
      char namebuf[32];
      if(name_len<sizeof(namebuf)){
        for(size_t k=0;k<name_len;k++)namebuf[k]=(char)tolower((unsigned char)raw[line_start+k]);
        namebuf[name_len]='\0';
        if(strcmp(namebuf,"transfer-encoding")==0){
          for(size_t p=0;p+7<=value_len;p++){const char*word="chunked";size_t w=0;while(w<7&&tolower((unsigned char)value[p+w])==word[w])w++;if(w==7){chunked=1;break;}}
        }else if(strcmp(namebuf,"content-length")==0){
          long long v=0;int any_digit=0;
          for(size_t p=0;p<value_len;p++){unsigned char c=(unsigned char)value[p];if(c>='0'&&c<='9'){any_digit=1;v=v*10+(c-'0');}else if(c!=' '&&c!='\t')break;}
          if(any_digit)content_length=v;
        }else if(strcmp(namebuf,"connection")==0){
          for(size_t p=0;p<value_len;p++){
            if(p+5<=value_len){const char*word="close";size_t w=0;while(w<5&&tolower((unsigned char)value[p+w])==word[w])w++;if(w==5)conn_close=1;}
            if(p+10<=value_len){const char*word="keep-alive";size_t w=0;while(w<10&&tolower((unsigned char)value[p+w])==word[w])w++;if(w==10)conn_keepalive=1;}
          }
        }
      }
    }
    line_start=line_end+1;
  }
  size_t body_start=header_end+4;
  int bodyless=(method&&strcmp(method,"HEAD")==0)||(status>=100&&status<200)||status==204||status==304;
  if(bodyless){
    *framed_end=body_start;*complete=1;
  }else if(chunked){
    size_t pos=body_start;
    for(;;){
      while(pos<len&&(raw[pos]==' '||raw[pos]=='\t'))pos++;
      size_t chunk_len=0;int any_digit=0;
      while(pos<len){
        unsigned char c=raw[pos];size_t digit;
        if(c>='0'&&c<='9')digit=(size_t)(c-'0');
        else if(c>='a'&&c<='f')digit=(size_t)(c-'a'+10);
        else if(c>='A'&&c<='F')digit=(size_t)(c-'A'+10);
        else break;
        any_digit=1;if(chunk_len>(SIZE_MAX-digit)/16)return;chunk_len=chunk_len*16+digit;pos++;
      }
      if(!any_digit)return;
      while(pos<len&&raw[pos]!='\r'&&raw[pos]!='\n')pos++;
      if(pos>=len)return;
      if(raw[pos]=='\r'){pos++;if(pos<len&&raw[pos]=='\n')pos++;}
      else pos++;
      if(chunk_len==0){
        /* consume trailer lines up to the blank line */
        for(;;){
          if(pos+1<len&&raw[pos]=='\r'&&raw[pos+1]=='\n'){pos+=2;break;}
          if(pos<len&&raw[pos]=='\n'){pos+=1;break;}
          if(pos>=len)return;
          while(pos<len&&raw[pos]!='\n')pos++;
          if(pos>=len)return;
          pos++;
        }
        *framed_end=pos;*complete=1;break;
      }
      if(chunk_len>len-pos)return;
      pos+=chunk_len;
      if(pos>=len)return;
      if(raw[pos]=='\r'){pos++;if(pos<len&&raw[pos]=='\n')pos++;}
      else if(raw[pos]=='\n')pos++;
      else return;
    }
  }else if(content_length>=0){
    if((uint64_t)content_length>UINT64_MAX-(uint64_t)body_start)return;
    if(len-body_start<(size_t)content_length)return;
    *framed_end=body_start+(size_t)content_length;*complete=1;
  }else{
    return;
  }
  if(!*complete)return;
  if(conn_close)return;
  if(http10&&!conn_keepalive)return;
  *reusable=1;
}
static int64_t swpl_http_pool_take(const char*host,int64_t port,int secure,const char*ca_file){
  SwplHttpPoolEntry **link=&swpl_http_pool;
  while(*link){
    SwplHttpPoolEntry*e=*link;
    if(e->port==port&&e->secure==secure&&strcmp(e->host,host)==0&&strcmp(e->ca_file,ca_file)==0){
      *link=e->next;int64_t id=e->handle_id;free(e->ca_file);free(e);return id;
    }
    link=&(*link)->next;
  }
  return -1;
}
static int swpl_http_pool_put(int64_t handle_id,const char*host,int64_t port,int secure,const char*ca_file){
  int count=0;SwplHttpPoolEntry*tail=NULL;
  for(SwplHttpPoolEntry*e=swpl_http_pool;e;e=e->next){count++;tail=e;}
  if(count>=8&&tail){/* evict oldest (list tail): close it for real */
    SwplHttpPoolEntry**link=&swpl_http_pool;while(*link&&(*link)->next)link=&(*link)->next;
    SwplHttpPoolEntry*dead=*link;*link=NULL;int64_t dead_id=dead->handle_id;free(dead->ca_file);free(dead);
    (void)swpl_tcp_close(dead_id);
  }
  SwplHttpPoolEntry*e=(SwplHttpPoolEntry*)calloc(1,sizeof(*e));
  if(!e)return 0;
  e->ca_file=(char*)malloc(strlen(ca_file)+1);
  if(!e->ca_file){free(e);return 0;}
  strcpy(e->ca_file,ca_file);
  e->handle_id=handle_id;e->port=port;e->secure=secure;
  strncpy(e->host,host,sizeof(e->host)-1);
  e->next=swpl_http_pool;swpl_http_pool=e;return 1;
}
static unsigned char swpl_http_recv_buffer[65536];
static int64_t swpl_http_handle_recv(SwplTcpHandle*handle,unsigned char*buffer,size_t capacity){
  if(handle->http_leftover_len){
    size_t take=handle->http_leftover_len<capacity?handle->http_leftover_len:capacity;
    memcpy(buffer,handle->http_leftover,take);
    memmove(handle->http_leftover,handle->http_leftover+take,handle->http_leftover_len-take);
    handle->http_leftover_len-=take;
    return (int64_t)take;
  }
  return swpl_transport_recv(handle,buffer,capacity);
}
/* Send one request on `handle` and buffer the full framed response.
 * Returns 1 on a complete response, 0 on clean EOF before any byte,
 * -1 on transport error/overflow (exception already raised on -1
 * by the caller-visible paths below via return conventions). */
static int swpl_http_exchange(SwplTcpHandle*handle,const char*method,const unsigned char*header,size_t header_len,const unsigned char*body,size_t body_len,unsigned char**raw_out,size_t*raw_len_out){
  *raw_out=NULL;*raw_len_out=0;
  /* One write for header+body: two send() calls stall on Nagle
   * against a delayed-ACK peer (~40-50 ms per request — measured on
   * facebook_comments pagination). One buffer, one send_all. */
  {
    size_t total_len=header_len+body_len;
    unsigned char*request=(unsigned char*)malloc(total_len?total_len:1);
    if(!request)return -4;
    if(header_len)memcpy(request,header,header_len);
    if(body_len)memcpy(request+header_len,body,body_len);
    int sent_ok=swpl_http_send_all(handle,request,total_len);
    free(request);
    if(!sent_ok)return -1;
  }
  unsigned char*raw=NULL;size_t raw_len=0,raw_cap=0;
  for(;;){
    size_t framed_end;int complete,reusable;
    swpl_http_framing(raw?raw:swpl_http_recv_buffer,raw_len,method,&framed_end,&complete,&reusable);
    if(complete){
      /* Interim 1xx heads (100-continue / 103) precede the final
       * response: drop them and keep reading the real response. */
      int interim=0;
      if(raw&&raw_len>=12&&memcmp(raw,"HTTP/",5)==0){
        size_t p=0;while(p<raw_len&&raw[p]!=' ')p++;
        if(p<raw_len){size_t q=p+1;int st=0;while(q<raw_len&&raw[q]>='0'&&raw[q]<='9'){st=st*10+(raw[q]-'0');q++;}if(st>=100&&st<200&&st!=101)interim=1;}
      }
      if(interim){memmove(raw,raw+framed_end,raw_len-framed_end);raw_len-=framed_end;continue;}
      break;
    }
    int64_t received=swpl_http_handle_recv(handle,swpl_http_recv_buffer,sizeof(swpl_http_recv_buffer));
    if(received<0){free(raw);return -1;}
    if(received==0){
      /* EOF: a partial buffer is a body-until-close response (valid
       * for HTTP/1.0 peers); surface it as 2, not reusable. */
      if(raw_len>0){*raw_out=raw;*raw_len_out=raw_len;return 2;}
      free(raw);return 0;
    }
    if(raw_len+(size_t)received>16u*1024u*1024u){free(raw);return -3;}
    if(raw_len+(size_t)received>raw_cap){
      size_t cap=raw_cap?raw_cap:16384;
      while(cap<raw_len+(size_t)received)cap*=2;
      unsigned char*next=(unsigned char*)realloc(raw,cap);
      if(!next){free(raw);return -4;}
      raw=next;raw_cap=cap;
    }
    memcpy(raw+raw_len,swpl_http_recv_buffer,(size_t)received);raw_len+=(size_t)received;
  }
  *raw_out=raw;*raw_len_out=raw_len;return 1;
}
static int64_t swpl_http_fresh_connect(const char*host,int64_t port,int secure,const char*ca_file,int64_t timeout_ms){
  char*host_owned=(char*)malloc(strlen(host)+1);char*url_host_owned=(char*)malloc(strlen(host)+1);
  char*ca_owned=(char*)malloc(strlen(ca_file)+1);
  if(!host_owned||!url_host_owned||!ca_owned){free(host_owned);free(url_host_owned);free(ca_owned);swpl_exception_raise_named("MemoryError","unable to allocate HTTP connection strings");return -1;}
  strcpy(host_owned,host);strcpy(url_host_owned,host);strcpy(ca_owned,ca_file);
  int64_t host_id_owned=swpl_string_store_owned(host_owned);
  int64_t host_id_for_tls=swpl_string_store_owned(url_host_owned);
  int64_t ca_id=swpl_string_store_owned(ca_owned);
  if(host_id_owned<0||host_id_for_tls<0||ca_id<0)return -1;
  return secure?swpl_tls_connect_ids(host_id_for_tls,port,ca_id,timeout_ms):
                swpl_tcp_connect_timeout_ids(host_id_owned,port,timeout_ms);
}
static int swpl_http_caller_wants_close(const char*extra_headers){
  if(!extra_headers)return 0;
  size_t n=strlen(extra_headers);
  for(size_t i=0;i+10<=n;i++){
    const char*word="connection:";size_t w=0;
    while(w<10&&tolower((unsigned char)extra_headers[i+w])==word[w])w++;
    if(w!=10)continue;
    size_t p=i+10;while(p<n&&(extra_headers[p]==' '||extra_headers[p]=='\t'))p++;
    const char*close_word="close";w=0;
    while(w<5&&p+w<n&&tolower((unsigned char)extra_headers[p+w])==close_word[w])w++;
    if(w==5)return 1;
  }
  return 0;
}
static void*swpl_http_request_impl(int64_t method_id,int64_t url_id,void*body_value,int64_t timeout_ms,int64_t ca_file_id,const char*extra_headers){
  const char*method=swpl_string_lookup(method_id),*url=swpl_string_lookup(url_id);
  const char*ca_file=swpl_string_lookup(ca_file_id);
  SwplNativeList*body=swpl_find_native_list(body_value);
  if(!swpl_http_token_valid(method)||!url||!body||!ca_file){swpl_exception_raise_named("ValueError","HTTP request expects a method, URL, byte list, and CA file string");return NULL;}
  if(timeout_ms<0){swpl_exception_raise_named("ValueError","HTTP timeout must be non-negative milliseconds");return NULL;}
  char host[256],authority[512],path[4096];int64_t port=0;int secure=0;
  if(!swpl_http_parse_url(url,host,sizeof(host),authority,sizeof(authority),path,sizeof(path),&port,&secure)){
    swpl_exception_raise_named("ValueError","HTTP URL must be a valid http:// or https:// URL without user information");return NULL;
  }
  if(body->len>(size_t)INT_MAX){swpl_exception_raise_named("OverflowError","HTTP request body exceeds platform limit");return NULL;}
  for(size_t i=0;i<body->len;i++)if(body->items[i]<0||body->items[i]>255){
    swpl_exception_raise_named("ValueError","HTTP body byte values must be between 0 and 255");return NULL;
  }
  unsigned char*request_body=(unsigned char*)malloc(body->len?body->len:1);
  if(!request_body){swpl_exception_raise_named("MemoryError","unable to allocate HTTP request body");return NULL;}
  for(size_t i=0;i<body->len;i++)request_body[i]=(unsigned char)body->items[i];
  char host_copy[sizeof(host)];strcpy(host_copy,host);
  if(!extra_headers)extra_headers="";
  int caller_close=swpl_http_caller_wants_close(extra_headers);
  /* Keep-alive pool first: a pooled connection skips TCP+TLS entirely.
   * The caller may still close via its own Connection header. */
  int64_t handle=caller_close?-1:swpl_http_pool_take(host_copy,port,secure,ca_file);
  int reused_conn=handle>=0;
  if(handle<0){
    handle=swpl_http_fresh_connect(host_copy,port,secure,ca_file,timeout_ms);
    if(handle<0){free(request_body);return NULL;}
  }
  if(timeout_ms>0&&!swpl_tcp_set_timeout(handle,timeout_ms,timeout_ms)){free(request_body);(void)swpl_tcp_close(handle);return NULL;}
  const char*default_content_type=swpl_http_has_content_type(extra_headers)?"":"Content-Type: application/octet-stream\r\n";
  const char*connection_value=caller_close?"close":"keep-alive";
  int header_size=snprintf(NULL,0,"%s %s HTTP/1.1\r\nHost: %s\r\nConnection: %s\r\nAccept: */*\r\n%sContent-Length: %zu\r\n%sUser-Agent: SWPL/0.7\r\n\r\n",method,path,authority,connection_value,extra_headers,body->len,default_content_type);
  if(header_size<0){free(request_body);(void)swpl_tcp_close(handle);swpl_exception_raise_named("RuntimeError","unable to format HTTP request");return NULL;}
  size_t header_length=(size_t)header_size;
  char*header=(char*)malloc(header_length+1);
  if(!header){free(request_body);(void)swpl_tcp_close(handle);swpl_exception_raise_named("MemoryError","unable to allocate HTTP request");return NULL;}
  (void)snprintf(header,header_length+1,"%s %s HTTP/1.1\r\nHost: %s\r\nConnection: %s\r\nAccept: */*\r\n%sContent-Length: %zu\r\n%sUser-Agent: SWPL/0.7\r\n\r\n",method,path,authority,connection_value,extra_headers,body->len,default_content_type);
  SwplTcpHandle*socket_handle=swpl_tcp_require(handle);
  unsigned char*raw=NULL;size_t raw_len=0;
  int exchange=socket_handle?swpl_http_exchange(socket_handle,method,(const unsigned char*)header,header_length,request_body,body->len,&raw,&raw_len):-1;
  if(exchange!=1&&exchange!=2&&reused_conn&&(exchange==0||exchange==-1)){
    /* The server closed the idle pooled connection: reconnect once
     * and resend (no response byte was ever received). */
    (void)swpl_tcp_close(handle);reused_conn=0;
    handle=swpl_http_fresh_connect(host_copy,port,secure,ca_file,timeout_ms);
    if(handle<0){free(header);free(request_body);return NULL;}
    if(timeout_ms>0&&!swpl_tcp_set_timeout(handle,timeout_ms,timeout_ms)){free(header);free(request_body);(void)swpl_tcp_close(handle);return NULL;}
    socket_handle=swpl_tcp_require(handle);
    exchange=socket_handle?swpl_http_exchange(socket_handle,method,(const unsigned char*)header,header_length,request_body,body->len,&raw,&raw_len):-1;
  }
  free(header);free(request_body);
  if(exchange==-3){(void)swpl_tcp_close(handle);swpl_exception_raise_named("OverflowError","HTTP response exceeds the 16 MiB runtime limit");return NULL;}
  if(exchange==-4){(void)swpl_tcp_close(handle);swpl_exception_raise_named("MemoryError","unable to buffer HTTP response");return NULL;}
  if(exchange!=1&&exchange!=2){(void)swpl_tcp_close(handle);swpl_exception_raise_named("OSError",exchange==-1?"HTTP request send/receive failed":"HTTP response receive failed (connection closed)");return NULL;}
  /* Return a cleanly framed response to the pool for the next
   * request (the facebook_comments pattern: same origin, page after
   * page). Bytes past the frame are kept as the next head start. */
  int pooled=0;
  {
    size_t framed_end=0;int framing_complete=0,reusable=0;
    if(exchange==1)swpl_http_framing(raw,raw_len,method,&framed_end,&framing_complete,&reusable);
    if(exchange==1&&framing_complete&&reusable&&!caller_close){
      SwplTcpHandle*sh=swpl_tcp_require(handle);
      if(sh){
        size_t extra=raw_len>framed_end?raw_len-framed_end:0;int ok=1;
        if(extra){
          if(sh->http_leftover_len+extra>sh->http_leftover_cap){
            size_t cap=sh->http_leftover_cap?sh->http_leftover_cap:4096;
            while(cap<sh->http_leftover_len+extra)cap*=2;
            unsigned char*next=(unsigned char*)realloc(sh->http_leftover,cap);
            if(!next)ok=0;else{sh->http_leftover=next;sh->http_leftover_cap=cap;}
          }
          if(ok){memcpy(sh->http_leftover+sh->http_leftover_len,raw+framed_end,extra);sh->http_leftover_len+=extra;}
        }
        if(ok&&swpl_http_pool_put(handle,host_copy,port,secure,ca_file))pooled=1;
      }
    }
  }
  if(!pooled){if(!swpl_tcp_close(handle)){free(raw);return NULL;}}
  /* Decode a Transfer-Encoding: chunked body in place (servers such as
   * web.facebook.com answer HTTP/1.1 GraphQL requests chunked). */
  size_t header_end=SIZE_MAX;
  for(size_t i=0;i+3<raw_len;i++)if(raw[i]=='\r'&&raw[i+1]=='\n'&&raw[i+2]=='\r'&&raw[i+3]=='\n'){header_end=i;break;}
  int chunked=0;
  if(header_end!=SIZE_MAX){
    const char*needle="transfer-encoding:";size_t needle_len=strlen(needle);
    for(size_t i=0;i+needle_len<=header_end&&!chunked;i++){
      if(i>0&&raw[i-1]!='\n')continue;
      size_t j=0;while(j<needle_len&&tolower((unsigned char)raw[i+j])==needle[j])j++;
      if(j!=needle_len)continue;
      size_t line_end=i+needle_len;while(line_end<header_end&&raw[line_end]!='\r'&&raw[line_end]!='\n')line_end++;
      for(size_t k=i+needle_len;k+7<=line_end;k++){
        const char*word="chunked";size_t w=0;while(w<7&&tolower((unsigned char)raw[k+w])==word[w])w++;
        if(w==7){chunked=1;break;}
      }
    }
  }
  if(chunked){
    size_t src=header_end+4,dst=src;int malformed=0;
    while(!malformed){
      while(src<raw_len&&(raw[src]==' '||raw[src]=='\t'))src++;
      size_t chunk_len=0;int any_digit=0;
      while(src<raw_len){
        unsigned char c=raw[src];size_t digit;
        if(c>='0'&&c<='9')digit=(size_t)(c-'0');
        else if(c>='a'&&c<='f')digit=(size_t)(c-'a'+10);
        else if(c>='A'&&c<='F')digit=(size_t)(c-'A'+10);
        else break;
        any_digit=1;
        if(chunk_len>(SIZE_MAX-digit)/16){malformed=1;break;}
        chunk_len=chunk_len*16+digit;src++;
      }
      if(!any_digit)malformed=1;
      while(src<raw_len&&raw[src]!='\r'&&raw[src]!='\n')src++;
      if(src<raw_len&&raw[src]=='\r'){src++;if(src<raw_len&&raw[src]=='\n')src++;}
      else if(src<raw_len&&raw[src]=='\n')src++;
      else malformed=1;
      if(malformed)break;
      if(chunk_len==0)break;
      if(chunk_len>raw_len-src){malformed=1;break;}
      memmove(raw+dst,raw+src,chunk_len);
      dst+=chunk_len;src+=chunk_len;
      if(src<raw_len&&raw[src]=='\r'){src++;if(src<raw_len&&raw[src]=='\n')src++;}
      else if(src<raw_len&&raw[src]=='\n')src++;
      else malformed=1;
    }
    if(malformed){free(raw);if(pooled){swpl_http_pool_forget(handle);(void)swpl_tcp_close(handle);}swpl_exception_raise_named("RuntimeError","malformed chunked HTTP response");return NULL;}
    raw_len=dst;
  }
  SwplNativeList*response=(SwplNativeList*)swpl_list_new();
  if(!response){free(raw);if(pooled){swpl_http_pool_forget(handle);(void)swpl_tcp_close(handle);}return NULL;}
  if(raw_len){
    int64_t*items=(int64_t*)malloc(raw_len*sizeof(int64_t));
    if(!items){free(raw);if(pooled){swpl_http_pool_forget(handle);(void)swpl_tcp_close(handle);}swpl_exception_raise_named("MemoryError","unable to materialize HTTP response");return NULL;}
    for(size_t i=0;i<raw_len;i++)items[i]=(int64_t)raw[i];
    free(response->items);response->items=items;response->len=raw_len;response->cap=raw_len;
  }
  free(raw);
  return response;
}
void*swpl_http_request_ids(int64_t method_id,int64_t url_id,void*body_value,int64_t timeout_ms,int64_t ca_file_id){
  return swpl_http_request_impl(method_id,url_id,body_value,timeout_ms,ca_file_id,"");
}
void*swpl_http_request_bytes_h(int64_t method_id,int64_t url_id,void*body_value,int64_t timeout_ms,int64_t ca_file_id,int64_t headers_id){
  const char*headers=swpl_string_lookup(headers_id);
  if(!headers){swpl_exception_raise_named("ValueError","HTTP headers must be a valid string");return NULL;}
  if(!*headers)return swpl_http_request_impl(method_id,url_id,body_value,timeout_ms,ca_file_id,"");
  size_t n=strlen(headers);
  char*block=(char*)malloc(n+3);
  if(!block){swpl_exception_raise_named("MemoryError","unable to allocate HTTP headers");return NULL;}
  memcpy(block,headers,n);memcpy(block+n,"\r\n",3);
  void*result=swpl_http_request_impl(method_id,url_id,body_value,timeout_ms,ca_file_id,block);
  free(block);
  return result;
}
#if defined(SWPL_WITH_LIBCURL)
typedef struct SwplHttpBuffer { unsigned char*data;size_t len,cap;int overflow; } SwplHttpBuffer;
static int swpl_http_buffer_append(SwplHttpBuffer*buffer,const void*source,size_t count){
  if(buffer->overflow)return 0;
  if(buffer->len+count>16u*1024u*1024u){buffer->overflow=1;return 0;}
  if(buffer->len+count>buffer->cap){
    size_t cap=buffer->cap?buffer->cap:16384;
    while(cap<buffer->len+count)cap*=2;
    unsigned char*next=(unsigned char*)realloc(buffer->data,cap);
    if(!next){buffer->overflow=2;return 0;}
    buffer->data=next;buffer->cap=cap;
  }
  memcpy(buffer->data+buffer->len,source,count);buffer->len+=count;return 1;
}
static size_t swpl_http_body_callback(void*pointer,size_t size,size_t nmemb,void*userdata){
  SwplHttpBuffer*buffer=(SwplHttpBuffer*)userdata;size_t count=size*nmemb;
  return swpl_http_buffer_append(buffer,pointer,count)?count:0;
}
static size_t swpl_http_header_callback(void*pointer,size_t size,size_t nmemb,void*userdata){
  SwplHttpBuffer*buffer=(SwplHttpBuffer*)userdata;size_t count=size*nmemb;
  /* Interim responses (100-continue, 103 Early Hints): a fresh status line
   * after a completed header block restarts the buffered headers so callers
   * only ever see the final response head. */
  if(buffer->len>0&&count>=5&&memcmp(pointer,"HTTP/",5)==0)buffer->len=0;
  return swpl_http_buffer_append(buffer,pointer,count)?count:0;
}
#endif
void*swpl_http_request_bytes_hv(int64_t method_id,int64_t url_id,void*body_value,int64_t timeout_ms,int64_t ca_file_id,int64_t headers_id,int64_t http_version){
#if !defined(SWPL_WITH_LIBCURL)
  (void)method_id;(void)url_id;(void)body_value;(void)timeout_ms;(void)ca_file_id;(void)headers_id;(void)http_version;
  swpl_exception_raise_named("OSError","http_request_bytes_hv requires libcurl with HTTP/2/HTTP/3 support (build with libcurl development files available); the HTTP/1.1 builtin remains available");
  return NULL;
#else
  const char*method=swpl_string_lookup(method_id),*url=swpl_string_lookup(url_id);
  const char*ca_file=swpl_string_lookup(ca_file_id);
  const char*headers=swpl_string_lookup(headers_id);
  SwplNativeList*body=swpl_find_native_list(body_value);
  if(!swpl_http_token_valid(method)||!url||!body||!ca_file||!headers){swpl_exception_raise_named("ValueError","HTTP request expects a method, URL, byte list, CA file string, and headers string");return NULL;}
  if(timeout_ms<0){swpl_exception_raise_named("ValueError","HTTP timeout must be non-negative milliseconds");return NULL;}
  if(http_version<0||http_version>3){swpl_exception_raise_named("ValueError","http_version must be 0 (auto), 1, 2, or 3");return NULL;}
  if(body->len>(size_t)INT_MAX){swpl_exception_raise_named("OverflowError","HTTP request body exceeds platform limit");return NULL;}
  for(size_t i=0;i<body->len;i++)if(body->items[i]<0||body->items[i]>255){
    swpl_exception_raise_named("ValueError","HTTP body byte values must be between 0 and 255");return NULL;
  }
  unsigned char*request_body=(unsigned char*)malloc(body->len?body->len:1);
  if(!request_body){swpl_exception_raise_named("MemoryError","unable to allocate HTTP request body");return NULL;}
  for(size_t i=0;i<body->len;i++)request_body[i]=(unsigned char)body->items[i];
  char*headers_copy=NULL;struct curl_slist*header_list=NULL;
  if(*headers){
    size_t headers_len=strlen(headers);
    headers_copy=(char*)malloc(headers_len+1);
    if(!headers_copy){free(request_body);swpl_exception_raise_named("MemoryError","unable to allocate HTTP headers");return NULL;}
    memcpy(headers_copy,headers,headers_len+1);
    char*cursor=headers_copy;
    while(*cursor){
      char*line_end=strpbrk(cursor,"\r\n");
      if(line_end)*line_end='\0';
      if(*cursor)header_list=curl_slist_append(header_list,cursor);
      if(!line_end)break;
      cursor=line_end+1;
      while(*cursor=='\r'||*cursor=='\n')cursor++;
    }
  }
  /* Connection reuse: keep one easy handle per origin (+CA file) so
   * HTTP/2 streams and TLS sessions survive across requests, exactly
   * like a requests.Session adapter pool. Reset before each use. */
  char origin_key[1024];
  {
    const char*authority=strstr(url,"://");
    authority=authority?authority+3:url;
    const char*slash=strchr(authority,'/');
    size_t prefix_len=slash?(size_t)(slash-url):strlen(url);
    if(prefix_len>=sizeof(origin_key)-300)prefix_len=sizeof(origin_key)-300;
    memcpy(origin_key,url,prefix_len);origin_key[prefix_len]='\0';
    strncat(origin_key,"\n",sizeof(origin_key)-strlen(origin_key)-1);
    strncat(origin_key,ca_file,sizeof(origin_key)-strlen(origin_key)-1);
  }
  CURL*curl=NULL;
  if(swpl_curl_cached_handle&&swpl_curl_cached_origin&&strcmp(swpl_curl_cached_origin,origin_key)==0){
    curl=swpl_curl_cached_handle;
    curl_easy_reset(curl);
  }else{
    if(swpl_curl_cached_handle)curl_easy_cleanup(swpl_curl_cached_handle);
    free(swpl_curl_cached_origin);swpl_curl_cached_origin=NULL;swpl_curl_cached_handle=NULL;
    curl=curl_easy_init();
    if(curl){
      swpl_curl_cached_origin=(char*)malloc(strlen(origin_key)+1);
      if(swpl_curl_cached_origin){strcpy(swpl_curl_cached_origin,origin_key);swpl_curl_cached_handle=curl;}
    }
  }
  if(!curl){free(headers_copy);free(request_body);swpl_exception_raise_named("MemoryError","unable to initialize HTTP client");return NULL;}
  SwplHttpBuffer response_headers={0,0,0,0},response_body={0,0,0,0};
  char error_buffer[CURL_ERROR_SIZE];error_buffer[0]='\0';
  long curl_http_version=http_version==1?CURL_HTTP_VERSION_1_1:http_version==3?CURL_HTTP_VERSION_3:CURL_HTTP_VERSION_2_0;
  CURLcode setup=curl_easy_setopt(curl,CURLOPT_URL,url);
  setup|=curl_easy_setopt(curl,CURLOPT_CUSTOMREQUEST,method);
  setup|=curl_easy_setopt(curl,CURLOPT_POSTFIELDS,(const char*)request_body);
  setup|=curl_easy_setopt(curl,CURLOPT_POSTFIELDSIZE,(long)body->len);
  setup|=curl_easy_setopt(curl,CURLOPT_HTTPHEADER,header_list);
  setup|=curl_easy_setopt(curl,CURLOPT_WRITEFUNCTION,swpl_http_body_callback);
  setup|=curl_easy_setopt(curl,CURLOPT_WRITEDATA,&response_body);
  setup|=curl_easy_setopt(curl,CURLOPT_HEADERFUNCTION,swpl_http_header_callback);
  setup|=curl_easy_setopt(curl,CURLOPT_HEADERDATA,&response_headers);
  setup|=curl_easy_setopt(curl,CURLOPT_HTTP_VERSION,curl_http_version);
  setup|=curl_easy_setopt(curl,CURLOPT_USERAGENT,"SWPL/0.7");
  setup|=curl_easy_setopt(curl,CURLOPT_FOLLOWLOCATION,0L);
  setup|=curl_easy_setopt(curl,CURLOPT_NOSIGNAL,1L);
  setup|=curl_easy_setopt(curl,CURLOPT_ERRORBUFFER,error_buffer);
  if(strcmp(method,"HEAD")==0)setup|=curl_easy_setopt(curl,CURLOPT_NOBODY,1L);
  if(timeout_ms>0){
    setup|=curl_easy_setopt(curl,CURLOPT_TIMEOUT_MS,timeout_ms);
    setup|=curl_easy_setopt(curl,CURLOPT_CONNECTTIMEOUT_MS,timeout_ms);
  }
  if(*ca_file)setup|=curl_easy_setopt(curl,CURLOPT_CAINFO,ca_file);
  CURLcode result_code=CURLE_FAILED_INIT;
  char failure_message[512];failure_message[0]='\0';
  if(setup==CURLE_OK){
    result_code=curl_easy_perform(curl);
    if(result_code!=CURLE_OK){
      const char*detail=error_buffer[0]?error_buffer:curl_easy_strerror(result_code);
      (void)snprintf(failure_message,sizeof(failure_message),"HTTP request failed (%s): %s",curl_easy_strerror(result_code),detail);
    }
  }else{
    (void)snprintf(failure_message,sizeof(failure_message),"unable to configure HTTP request (%s)",curl_easy_strerror(setup));
  }
  if(curl!=swpl_curl_cached_handle)curl_easy_cleanup(curl);
  curl_slist_free_all(header_list);
  free(headers_copy);free(request_body);
  if(result_code!=CURLE_OK){
    const char*exception_name="OSError";
    if(response_body.overflow||response_headers.overflow){
      if(response_body.overflow==2||response_headers.overflow==2)exception_name="MemoryError";
      else exception_name="OverflowError";
      free(response_headers.data);free(response_body.data);
      swpl_exception_raise_named(exception_name,exception_name[0]=='M'?"unable to buffer HTTP response":"HTTP response exceeds the 16 MiB runtime limit");
      return NULL;
    }
    if(result_code==CURLE_OPERATION_TIMEDOUT)exception_name="TimeoutError";
    else if(result_code==CURLE_URL_MALFORMAT)exception_name="ValueError";
    free(response_headers.data);free(response_body.data);
    swpl_exception_raise_named(exception_name,failure_message);
    return NULL;
  }
  size_t total=response_headers.len+response_body.len;
  if(total>16u*1024u*1024u){
    free(response_headers.data);free(response_body.data);
    swpl_exception_raise_named("OverflowError","HTTP response exceeds the 16 MiB runtime limit");
    return NULL;
  }
  SwplNativeList*response=(SwplNativeList*)swpl_list_new();
  if(!response){free(response_headers.data);free(response_body.data);return NULL;}
  if(total){
    int64_t*items=(int64_t*)malloc(total*sizeof(int64_t));
    if(!items){free(response_headers.data);free(response_body.data);swpl_exception_raise_named("MemoryError","unable to materialize HTTP response");return NULL;}
    for(size_t i=0;i<response_headers.len;i++)items[i]=(int64_t)response_headers.data[i];
    for(size_t i=0;i<response_body.len;i++)items[response_headers.len+i]=(int64_t)response_body.data[i];
    free(response->items);response->items=items;response->len=total;response->cap=total;
  }
  free(response_headers.data);free(response_body.data);
  return response;
#endif
}
void *swpl_str_split_ids(int64_t text_id,int64_t separator_id){
  const char*text=swpl_string_lookup(text_id),*separator=swpl_string_lookup(separator_id);
  if(!text||!separator){swpl_exception_raise_named("ValueError","split expects valid strings");return NULL;}
  size_t separator_length=strlen(separator);
  if(!separator_length){swpl_exception_raise_named("ValueError","split separator cannot be empty");return NULL;}
  SwplNativeList*parts=(SwplNativeList*)swpl_list_new();if(!parts)return NULL;
  const char*start=text,*match;
  while((match=strstr(start,separator))!=NULL){
    size_t length=(size_t)(match-start);int64_t id=swpl_string_store_borrowed_len(start,length);
    if(id<0)return parts;
    swpl_list_push(parts,id);
    if(swpl_exception_pending())return parts;
    start=match+separator_length;
  }
  size_t length=strlen(start);int64_t id=swpl_string_store_borrowed_len(start,length);
  if(id>=0)swpl_list_push(parts,id);
  return parts;
}
int64_t swpl_str_join_ids(int64_t separator_id,void*parts_value){
  const char*separator=swpl_string_lookup(separator_id);
  SwplNativeList*parts=swpl_find_native_list(parts_value);
  if(!separator||!parts){swpl_exception_raise_named("TypeError","join expects a string separator and native list");return -1;}
  size_t separator_length=swpl_cached_bytelen(separator_id,separator),length=0;
  for(size_t i=0;i<parts->len;i++){
    const char*value=swpl_string_lookup(parts->items[i]);
    if(!value){swpl_exception_raise_named("TypeError","join items must all be strings");return -1;}
    size_t item_length=swpl_cached_bytelen(parts->items[i],value);
    if(item_length>SIZE_MAX-length){swpl_exception_raise_named("OverflowError","joined string size overflow");return -1;}
    length+=item_length;
    if(i&&separator_length>SIZE_MAX-length){swpl_exception_raise_named("OverflowError","joined string size overflow");return -1;}
    if(i)length+=separator_length;
  }
  if(length==SIZE_MAX){swpl_exception_raise_named("OverflowError","joined string size overflow");return -1;}
  char*joined=(char*)malloc(length+1);if(!joined){swpl_exception_raise_named("MemoryError","unable to allocate joined string");return -1;}
  char*cursor=joined;
  for(size_t i=0;i<parts->len;i++){
    if(i){memcpy(cursor,separator,separator_length);cursor+=separator_length;}
    const char*value=swpl_string_lookup(parts->items[i]);size_t item_length=swpl_cached_bytelen(parts->items[i],value);
    memcpy(cursor,value,item_length);cursor+=item_length;
  }
  *cursor='\0';return swpl_string_store_owned_len(joined,length);
}
int64_t swpl_str_replace_ids(int64_t text_id,int64_t old_id,int64_t new_id){
  const char*text=swpl_string_lookup(text_id),*old=swpl_string_lookup(old_id),*replacement=swpl_string_lookup(new_id);
  if(!text||!old||!replacement){swpl_exception_raise_named("ValueError","replace expects valid strings");return -1;}
  size_t text_length=strlen(text),old_length=strlen(old),new_length=strlen(replacement);
  if(!old_length){swpl_exception_raise_named("ValueError","replace target cannot be empty");return -1;}
  size_t count=0;const char*scan=text;
  while((scan=strstr(scan,old))!=NULL){count++;scan+=old_length;}
  size_t output_length=text_length;
  if(new_length>=old_length){
    size_t growth=new_length-old_length;
    if(growth&&count>(SIZE_MAX-output_length)/growth){swpl_exception_raise_named("OverflowError","replaced string size overflow");return -1;}
    output_length+=count*growth;
  }else output_length-=count*(old_length-new_length);
  if(output_length==SIZE_MAX){swpl_exception_raise_named("OverflowError","replaced string size overflow");return -1;}
  char*output=(char*)malloc(output_length+1);if(!output){swpl_exception_raise_named("MemoryError","unable to allocate replaced string");return -1;}
  const char*source=text;char*target=output;const char*match;
  while((match=strstr(source,old))!=NULL){
    size_t prefix=(size_t)(match-source);memcpy(target,source,prefix);target+=prefix;
    memcpy(target,replacement,new_length);target+=new_length;source=match+old_length;
  }
  size_t tail=strlen(source);memcpy(target,source,tail+1);
  return swpl_string_store_owned(output);
}
int64_t swpl_str_slice_ids(int64_t text_id,int64_t start,int64_t stop){
  const char*text=swpl_string_lookup(text_id);
  if(!text){swpl_exception_raise_named("ValueError","str_slice expects a valid string");return -1;}
  size_t length=strlen(text);
  int64_t lo=start<0?0:start,hi=stop<0?0:stop;
  if((uint64_t)lo>(uint64_t)length)lo=(int64_t)length;
  if((uint64_t)hi>(uint64_t)length)hi=(int64_t)length;
  if(hi<lo)hi=lo;
  size_t count=(size_t)(hi-lo);
  char*copy=(char*)malloc(count+1);
  if(!copy){swpl_exception_raise_named("MemoryError","unable to allocate string slice");return -1;}
  memcpy(copy,text+(size_t)lo,count);copy[count]='\0';
  return swpl_string_store_owned(copy);
}
/* Python slice semantics for `obj[start:stop:step]`: flags bit0/1/2 mark
 * start/stop/step as given (absent parts arrive as None and clear the
 * bit). Bounds are normalized with CPython's algorithm: negative values
 * wrap by `length`, then clamp into [lower, upper] where the window
 * depends on the step sign. Step 0 is a ValueError. */
static int swpl_slice_bounds(int64_t length,int64_t flags,int64_t start,int64_t stop,int64_t step,int64_t*lo,int64_t*hi,int64_t*st){
  int64_t step_value=(flags&4)?step:1;
  if(step_value==0){swpl_exception_raise_named("ValueError","slice step cannot be zero");return 0;}
  int64_t lower=step_value>0?0:-1;
  int64_t upper=step_value>0?length:length-1;
  int64_t a=(flags&1)?start:(step_value>0?lower:upper);
  if(flags&1){if(a<0){a+=length;if(a<lower)a=lower;}else if(a>upper)a=upper;}
  int64_t b=(flags&2)?stop:(step_value>0?upper:lower);
  if(flags&2){if(b<0){b+=length;if(b<lower)b=lower;}else if(b>upper)b=upper;}
  *lo=a;*hi=b;*st=step_value;return 1;
}
int64_t swpl_slice_str_id(int64_t text_id,int64_t flags,int64_t start,int64_t stop,int64_t step){
  const char*text=swpl_string_lookup(text_id);
  if(!text){swpl_exception_raise_named("ValueError","slice expects a valid string");return -1;}
  size_t length=strlen(text);
  int64_t lo,hi,st;
  if(!swpl_slice_bounds((int64_t)length,flags,start,stop,step,&lo,&hi,&st))return -1;
  size_t count=0;
  if(st>0){for(int64_t i=lo;i<hi;i+=st)count++;}
  else{for(int64_t i=lo;i>hi;i+=st)count++;}
  char*copy=(char*)malloc(count+1);
  if(!copy){swpl_exception_raise_named("MemoryError","unable to allocate string slice");return -1;}
  size_t at=0;
  if(st>0){for(int64_t i=lo;i<hi;i+=st)copy[at++]=text[(size_t)i];}
  else{for(int64_t i=lo;i>hi;i+=st)copy[at++]=text[(size_t)i];}
  copy[at]='\0';
  return swpl_string_store_owned(copy);
}
int64_t swpl_slice_list_id(int64_t list,int64_t flags,int64_t start,int64_t stop,int64_t step){
  SwplNativeList*l=swpl_find_native_list((const void*)(uintptr_t)(uint64_t)list);
  if(!l){swpl_exception_raise_named("TypeError","list operation on null value");return 0;}
  int64_t lo,hi,st;
  if(!swpl_slice_bounds((int64_t)l->len,flags,start,stop,step,&lo,&hi,&st))return 0;
  void*out=swpl_list_new();if(!out)return 0;
  ((SwplNativeList*)out)->elem_kind=l->elem_kind;
  /* Flag bit 8 (parser starred-target desugar): result is a plain
   * list even when slicing a tuple-flagged list, matching Python
   * where `a, *rest = t` binds a list. Plain slices keep the flag. */
  ((SwplNativeList*)out)->is_tuple=(flags&8)?0:l->is_tuple;
  if(st>0){for(int64_t i=lo;i<hi;i+=st){swpl_list_push(out,l->items[(size_t)i]);if(swpl_exception_pending())return 0;}}
  else{for(int64_t i=lo;i>hi;i+=st){swpl_list_push(out,l->items[(size_t)i]);if(swpl_exception_pending())return 0;}}
  return (int64_t)(uintptr_t)out;
}
int64_t swpl_slice_any_id(int64_t box,int64_t flags,int64_t start,int64_t stop,int64_t step){
  SwplAnyValue*v=swpl_require_any(box);if(!v)return 0;
  if(v->tag==SWPL_ANY_STR){
    int64_t sliced=swpl_slice_str_id(v->payload,flags,start,stop,step);
    if(swpl_exception_pending())return 0;
    return swpl_any_box(SWPL_ANY_STR,sliced);
  }
  if(v->tag==SWPL_ANY_LIST){
    int64_t sliced=swpl_slice_list_id(v->payload,flags,start,stop,step);
    if(swpl_exception_pending())return 0;
    return swpl_any_box(SWPL_ANY_LIST,sliced);
  }
  swpl_exception_raise_named("TypeError","value is not sliceable (expected str or List)");
  return 0;
}
/* Packs a dynamic slice bound: INT64_MIN for None (omitted), the payload
 * for int/bool boxes, TypeError otherwise. */
int64_t swpl_any_bound_value(int64_t box){
  SwplAnyValue*v=swpl_require_any(box);if(!v)return 0;
  if(v->tag==SWPL_ANY_NONE)return INT64_MIN;
  if(v->tag==SWPL_ANY_INT||v->tag==SWPL_ANY_BOOL)return v->payload;
  swpl_exception_raise_named("TypeError","slice indices must be integers or None");
  return 0;
}
/* ---- shared dynamic buffer (regex and JSON) ---- */
typedef struct SwplStrBuf { char *buf; size_t len,cap; } SwplStrBuf;
static SWPL_ALWAYS_INLINE int swpl_sb_reserve(SwplStrBuf *b,size_t extra){
  if(extra>SIZE_MAX-b->len-1){swpl_exception_raise_named("OverflowError","string buffer overflow");return 0;}
  size_t need=b->len+extra+1;
  if(need<=b->cap)return 1;
  size_t cap=b->cap?b->cap:64;
  while(cap<need){if(cap>SIZE_MAX/2){cap=need;break;}cap*=2;}
  char *next=(char*)realloc(b->buf,cap);
  if(!next){swpl_exception_raise_named("MemoryError","unable to grow string buffer");return 0;}
  b->buf=next;b->cap=cap;return 1;
}
static SWPL_ALWAYS_INLINE int swpl_sb_putc(SwplStrBuf *b,char c){if(!swpl_sb_reserve(b,1))return 0;b->buf[b->len++]=c;b->buf[b->len]='\0';return 1;}
static SWPL_ALWAYS_INLINE int swpl_sb_putn(SwplStrBuf *b,const char *s,size_t n){if(!swpl_sb_reserve(b,n))return 0;memcpy(b->buf+b->len,s,n);b->len+=n;b->buf[b->len]='\0';return 1;}
static int swpl_sb_puts(SwplStrBuf *b,const char *s){return swpl_sb_putn(b,s,strlen(s));}
static int64_t swpl_sb_store(SwplStrBuf *b){
  if(!b->buf){char *empty=(char*)malloc(1);if(!empty){swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}empty[0]='\0';return swpl_string_store_owned(empty);}
  char *value=b->buf;b->buf=NULL;b->len=b->cap=0;return swpl_string_store_owned(value);
}
static int64_t swpl_store_slice(const char *start,size_t length){
  return swpl_string_store_borrowed_len(start,length);
}
/* ---- Python str method batch (upper/lower/strip/split/find/...) ---- */
static int swpl_py_ws(unsigned char c){return c==' '||(c>=0x09&&c<=0x0d)||c==0x1c||c==0x1d||c==0x1e||c==0x1f;}
static int64_t swpl_str_case_id(int64_t id,int upper){
  const unsigned char *text=(const unsigned char*)swpl_string_lookup(id);
  if(!text){swpl_exception_raise_named("TypeError","expected a string");return -1;}
  size_t len=strlen((const char*)text);
  char *copy=(char*)malloc(len+1);if(!copy){swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}
  for(size_t i=0;i<len;i++)copy[i]=(char)(upper?toupper(text[i]):tolower(text[i]));
  copy[len]='\0';return swpl_string_store_owned(copy);
}
int64_t swpl_str_upper_id(int64_t id){return swpl_str_case_id(id,1);}
int64_t swpl_str_lower_id(int64_t id){return swpl_str_case_id(id,0);}
int64_t swpl_str_title_id(int64_t id){
  const unsigned char *text=(const unsigned char*)swpl_string_lookup(id);
  if(!text){swpl_exception_raise_named("TypeError","expected a string");return -1;}
  size_t len=strlen((const char*)text);
  char *copy=(char*)malloc(len+1);if(!copy){swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}
  int prev_cased=0;
  for(size_t i=0;i<len;i++){
    unsigned char c=text[i];
    if(isalpha(c)){copy[i]=(char)(prev_cased?tolower(c):toupper(c));prev_cased=1;}
    else{copy[i]=(char)c;if(c<0x80)prev_cased=0;}
  }
  copy[len]='\0';return swpl_string_store_owned(copy);
}
int64_t swpl_str_capitalize_id(int64_t id){
  const unsigned char *text=(const unsigned char*)swpl_string_lookup(id);
  if(!text){swpl_exception_raise_named("TypeError","expected a string");return -1;}
  size_t len=strlen((const char*)text);
  char *copy=(char*)malloc(len+1);if(!copy){swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}
  for(size_t i=0;i<len;i++)copy[i]=(char)(i==0?toupper(text[i]):tolower(text[i]));
  copy[len]='\0';return swpl_string_store_owned(copy);
}
static int64_t swpl_str_strip_mode(int64_t id,int64_t mode,int64_t chars_id){
  const char *text=swpl_string_lookup(id);
  if(!text){swpl_exception_raise_named("TypeError","expected a string");return -1;}
  const char *chars=NULL;
  if(chars_id>=0){chars=swpl_string_lookup(chars_id);if(!chars){swpl_exception_raise_named("TypeError","strip arg must be str or None");return -1;}}
  size_t len=strlen(text),lo=0,hi=len;
  if(mode!=2)while(lo<hi&&(chars?strchr(chars,text[lo])!=NULL:swpl_py_ws((unsigned char)text[lo])))lo++;
  if(mode!=1)while(hi>lo&&(chars?strchr(chars,text[hi-1])!=NULL:swpl_py_ws((unsigned char)text[hi-1])))hi--;
  return swpl_store_slice(text+lo,hi-lo);
}
int64_t swpl_str_strip_id(int64_t id){return swpl_str_strip_mode(id,0,-1);}
int64_t swpl_str_lstrip_id(int64_t id){return swpl_str_strip_mode(id,1,-1);}
int64_t swpl_str_rstrip_id(int64_t id){return swpl_str_strip_mode(id,2,-1);}
int64_t swpl_str_strip_chars_id(int64_t id,int64_t chars){return swpl_str_strip_mode(id,0,chars);}
int64_t swpl_str_lstrip_chars_id(int64_t id,int64_t chars){return swpl_str_strip_mode(id,1,chars);}
int64_t swpl_str_rstrip_chars_id(int64_t id,int64_t chars){return swpl_str_strip_mode(id,2,chars);}
static void swpl_push_slice(SwplNativeList *parts,const char *start,size_t len){
  if(swpl_exception_pending())return;
  int64_t id=swpl_store_slice(start,len);
  if(id>=0)swpl_list_push(parts,id);
}
static void *swpl_str_split_ws_impl(int64_t id,int64_t maxsplit,int from_right){
  const char *text=swpl_string_lookup(id);
  if(!text){swpl_exception_raise_named("TypeError","expected a string");return NULL;}
  size_t len=strlen(text);
  size_t cap=8,count=0;
  size_t *starts=(size_t*)malloc(cap*sizeof(size_t)),*lens=(size_t*)malloc(cap*sizeof(size_t));
  if(!starts||!lens){free(starts);free(lens);swpl_exception_raise_named("MemoryError","unable to allocate split ranges");return NULL;}
  size_t i=0;
  while(i<len){
    while(i<len&&swpl_py_ws((unsigned char)text[i]))i++;
    if(i>=len)break;
    size_t s=i;
    while(i<len&&!swpl_py_ws((unsigned char)text[i]))i++;
    if(count==cap){size_t *ns=(size_t*)realloc(starts,(cap*2)*sizeof(size_t));if(!ns){free(starts);free(lens);swpl_exception_raise_named("MemoryError","unable to grow split ranges");return NULL;}starts=ns;size_t *nl=(size_t*)realloc(lens,(cap*2)*sizeof(size_t));if(!nl){free(starts);free(lens);swpl_exception_raise_named("MemoryError","unable to grow split ranges");return NULL;}lens=nl;cap*=2;}
    starts[count]=s;lens[count]=i-s;count++;
  }
  SwplNativeList *parts=(SwplNativeList*)swpl_list_new();
  if(!parts){free(starts);free(lens);return NULL;}
  int64_t limit=maxsplit<0?(int64_t)count:maxsplit;
  if(!from_right){
    int64_t take=(int64_t)count<limit?(int64_t)count:limit;
    for(int64_t k=0;k<take;k++)swpl_push_slice(parts,text+starts[k],lens[k]);
    if((int64_t)count>limit){size_t rs=starts[limit];size_t re=len;while(re>rs&&swpl_py_ws((unsigned char)text[re-1]))re--;swpl_push_slice(parts,text+rs,re-rs);}
  }else{
    if((int64_t)count>limit){
      size_t first_keep=(size_t)((int64_t)count-limit);
      size_t re=starts[first_keep];while(re>0&&swpl_py_ws((unsigned char)text[re-1]))re--;
      swpl_push_slice(parts,text,re);
      for(size_t k=first_keep;k<count;k++)swpl_push_slice(parts,text+starts[k],lens[k]);
    }else{
      for(size_t k=0;k<count;k++)swpl_push_slice(parts,text+starts[k],lens[k]);
    }
  }
  free(starts);free(lens);
  return parts;
}
void *swpl_str_split_ws_id(int64_t id,int64_t maxsplit){return swpl_str_split_ws_impl(id,maxsplit,0);}
void *swpl_str_rsplit_ws_id(int64_t id,int64_t maxsplit){return swpl_str_split_ws_impl(id,maxsplit,1);}
void *swpl_str_split_max_id(int64_t id,int64_t sep_id,int64_t maxsplit){
  const char *text=swpl_string_lookup(id),*sep=swpl_string_lookup(sep_id);
  if(!text||!sep){swpl_exception_raise_named("TypeError","split expects str arguments");return NULL;}
  size_t sl=strlen(sep);
  if(!sl){swpl_exception_raise_named("ValueError","empty separator");return NULL;}
  SwplNativeList *parts=(SwplNativeList*)swpl_list_new();if(!parts)return NULL;
  const char *start=text;int64_t done=0;
  for(;;){
    if(maxsplit>=0&&done>=maxsplit){swpl_push_slice(parts,start,strlen(start));break;}
    const char *m=strstr(start,sep);
    if(!m){swpl_push_slice(parts,start,strlen(start));break;}
    swpl_push_slice(parts,start,(size_t)(m-start));
    start=m+sl;done++;
  }
  return parts;
}
void *swpl_str_rsplit_sep_id(int64_t id,int64_t sep_id,int64_t maxsplit){
  const char *text=swpl_string_lookup(id),*sep=swpl_string_lookup(sep_id);
  if(!text||!sep){swpl_exception_raise_named("TypeError","rsplit expects str arguments");return NULL;}
  size_t sl=strlen(sep);
  if(!sl){swpl_exception_raise_named("ValueError","empty separator");return NULL;}
  size_t tlen=strlen(text);
  size_t cap=8,count=0;const char **hits=(const char**)malloc(cap*sizeof(const char*));
  if(!hits){swpl_exception_raise_named("MemoryError","unable to allocate split hits");return NULL;}
  const char *scan=text;
  while((scan=strstr(scan,sep))!=NULL){if(count==cap){cap*=2;const char **nh=(const char**)realloc(hits,cap*sizeof(const char*));if(!nh){free(hits);swpl_exception_raise_named("MemoryError","unable to grow split hits");return NULL;}hits=nh;}hits[count++]=scan;scan+=sl;}
  SwplNativeList *parts=(SwplNativeList*)swpl_list_new();
  if(!parts){free(hits);return NULL;}
  size_t first=0;
  if(maxsplit>=0&&(int64_t)count>maxsplit)first=count-(size_t)maxsplit;
  const char *start=text;
  for(size_t k=first;k<count;k++){swpl_push_slice(parts,start,(size_t)(hits[k]-start));start=hits[k]+sl;}
  swpl_push_slice(parts,start,tlen-(size_t)(start-text));
  free(hits);
  return parts;
}
void *swpl_str_splitlines_id(int64_t id,int64_t keepends){
  const char *text=swpl_string_lookup(id);
  if(!text){swpl_exception_raise_named("TypeError","expected a string");return NULL;}
  SwplNativeList *parts=(SwplNativeList*)swpl_list_new();if(!parts)return NULL;
  size_t len=strlen(text),start=0,i=0;
  while(i<len){
    unsigned char c=(unsigned char)text[i];
    size_t blen=0;
    if(c=='\n'||c=='\r'){blen=1;if(c=='\r'&&i+1<len&&text[i+1]=='\n')blen=2;}
    else if(c==0x0b||c==0x0c||(c>=0x1c&&c<=0x1e))blen=1;
    else if(c==0xc2&&i+1<len&&(unsigned char)text[i+1]==0x85)blen=2;
    else if(c==0xe2&&i+2<len&&(unsigned char)text[i+1]==0x80&&((unsigned char)text[i+2]==0xa8||(unsigned char)text[i+2]==0xa9))blen=3;
    if(blen){
      swpl_push_slice(parts,text+start,(i-start)+(keepends?(int64_t)blen:0));
      i+=blen;start=i;
    }else i++;
  }
  if(start<len)swpl_push_slice(parts,text+start,len-start);
  return parts;
}
static size_t swpl_cp_count(const char *text,size_t lo,size_t hi){
  size_t n=0,pos=lo;
  while(pos<hi){size_t w=swpl_utf8_codepoint_width((const unsigned char*)text+pos);if(!w||pos+w>hi)break;n++;pos+=w;}
  return n;
}
static size_t swpl_cp_to_byte(const char *text,size_t len,size_t cp_index){
  size_t n=0,pos=0;
  while(pos<len&&n<cp_index){size_t w=swpl_utf8_codepoint_width((const unsigned char*)text+pos);if(!w)break;pos+=w;n++;}
  return pos;
}
static int64_t swpl_str_find_mode(int64_t id,int64_t sub_id,int64_t start,int64_t end,int64_t mode){
  const char *text=swpl_string_lookup(id),*sub=swpl_string_lookup(sub_id);
  if(!text||!sub){swpl_exception_raise_named("TypeError","find expects str arguments");return -1;}
  size_t len=strlen(text),slen=strlen(sub);
  int64_t total=(int64_t)swpl_cp_count(text,0,len);
  int64_t s=start,e=end;
  if(s<0){s+=total;if(s<0)s=0;}
  if(e<0){e+=total;if(e<0)e=0;}
  if(s>total)s=total;
  if(e>total)e=total;
  size_t lo=swpl_cp_to_byte(text,len,(size_t)s),hi=swpl_cp_to_byte(text,len,(size_t)e);
  if(mode==4){
    if(!slen)return (int64_t)(e-s)+1;
    int64_t found=0;size_t pos=lo;
    while(pos+slen<=hi){if(memcmp(text+pos,sub,slen)==0){found++;pos+=slen;}else{size_t w=swpl_utf8_codepoint_width((const unsigned char*)text+pos);pos+=w?w:1;}}
    return found;
  }
  int64_t result=-1;
  if(mode==1||mode==3){
    if(slen==0)result=hi<=len?(int64_t)swpl_cp_count(text,0,hi):-1;
    else if(hi>=lo+slen){
      size_t pos=hi-slen;
      for(;;){if(memcmp(text+pos,sub,slen)==0){result=(int64_t)swpl_cp_count(text,0,pos);break;}if(pos==lo)break;pos--;size_t w=1;while(pos>lo&&(((unsigned char)text[pos]&0xc0)==0x80)){pos--;w++;}(void)w;}
    }
  }else{
    if(slen==0)result=s;
    else{
      size_t pos=lo;
      while(pos+slen<=hi){if(memcmp(text+pos,sub,slen)==0){result=(int64_t)swpl_cp_count(text,0,pos);break;}size_t w=swpl_utf8_codepoint_width((const unsigned char*)text+pos);pos+=w?w:1;}
    }
  }
  if(result<0&&(mode==2||mode==3))swpl_exception_raise_named("ValueError","substring not found");
  return result;
}
int64_t swpl_str_find_id(int64_t id,int64_t sub,int64_t start,int64_t end){return swpl_str_find_mode(id,sub,start,end,0);}
int64_t swpl_str_rfind_id(int64_t id,int64_t sub,int64_t start,int64_t end){return swpl_str_find_mode(id,sub,start,end,1);}
int64_t swpl_str_sub_index_id(int64_t id,int64_t sub,int64_t start,int64_t end){return swpl_str_find_mode(id,sub,start,end,2);}
int64_t swpl_str_sub_rindex_id(int64_t id,int64_t sub,int64_t start,int64_t end){return swpl_str_find_mode(id,sub,start,end,3);}
int64_t swpl_str_count_id(int64_t id,int64_t sub,int64_t start,int64_t end){return swpl_str_find_mode(id,sub,start,end,4);}
static int64_t swpl_str_parts_match(int64_t id,void *parts_value,int64_t mode,int64_t starts){
  const char *text=swpl_string_lookup(id);
  SwplNativeList *parts=swpl_find_native_list(parts_value);
  if(!text||!parts){swpl_exception_raise_named("TypeError","expected a string and a tuple/list of strings");return 0;}
  for(size_t i=0;i<parts->len;i++){
    int64_t item=parts->items[i];const char *piece=NULL;
    if(mode==1){SwplAnyValue *v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)item);if(v&&v->tag==SWPL_ANY_STR)piece=swpl_string_lookup(v->payload);}
    else piece=swpl_string_lookup(item);
    if(!piece){swpl_exception_raise_named("TypeError","expected a tuple of strings");return 0;}
    size_t plen=strlen(piece),tlen=strlen(text);
    if(starts){if(plen<=tlen&&memcmp(text,piece,plen)==0)return 1;}
    else if(plen<=tlen&&memcmp(text+tlen-plen,piece,plen)==0)return 1;
  }
  return 0;
}
int64_t swpl_str_starts_with_list_id(int64_t id,void *parts,int64_t mode){return swpl_str_parts_match(id,parts,mode,1);}
int64_t swpl_str_ends_with_list_id(int64_t id,void *parts,int64_t mode){return swpl_str_parts_match(id,parts,mode,0);}
int64_t swpl_str_removeprefix_id(int64_t id,int64_t prefix_id){
  const char *text=swpl_string_lookup(id),*prefix=swpl_string_lookup(prefix_id);
  if(!text||!prefix){swpl_exception_raise_named("TypeError","removeprefix expects str arguments");return -1;}
  size_t plen=strlen(prefix);
  if(strncmp(text,prefix,plen)==0)return swpl_store_slice(text+plen,strlen(text)-plen);
  return id;
}
int64_t swpl_str_removesuffix_id(int64_t id,int64_t suffix_id){
  const char *text=swpl_string_lookup(id),*suffix=swpl_string_lookup(suffix_id);
  if(!text||!suffix){swpl_exception_raise_named("TypeError","removesuffix expects str arguments");return -1;}
  size_t tlen=strlen(text),slen=strlen(suffix);
  if(slen<=tlen&&memcmp(text+tlen-slen,suffix,slen)==0)return swpl_store_slice(text,tlen-slen);
  return id;
}
int64_t swpl_str_replace_count_ids(int64_t id,int64_t old_id,int64_t new_id,int64_t count){
  const char *text=swpl_string_lookup(id),*old=swpl_string_lookup(old_id),*repl=swpl_string_lookup(new_id);
  if(!text||!old||!repl){swpl_exception_raise_named("TypeError","replace expects str arguments");return -1;}
  size_t tlen=strlen(text),olen=strlen(old);
  SwplStrBuf out;memset(&out,0,sizeof(out));
  if(!olen){
    int64_t done=0;size_t pos=0;
    for(;;){
      if(count<0||done<count){if(!swpl_sb_puts(&out,repl)){free(out.buf);return -1;}done++;}
      if(pos>=tlen)break;
      size_t w=swpl_utf8_codepoint_width((const unsigned char*)text+pos);if(!w)w=1;
      if(!swpl_sb_putn(&out,text+pos,w)){free(out.buf);return -1;}
      pos+=w;
    }
    return swpl_sb_store(&out);
  }
  size_t pos=0;int64_t done=0;
  while(pos<tlen){
    if((count<0||done<count)&&pos+olen<=tlen&&memcmp(text+pos,old,olen)==0){
      if(!swpl_sb_puts(&out,repl)){free(out.buf);return -1;}
      pos+=olen;done++;
    }else{
      size_t w=swpl_utf8_codepoint_width((const unsigned char*)text+pos);if(!w)w=1;
      if(!swpl_sb_putn(&out,text+pos,w)){free(out.buf);return -1;}
      pos+=w;
    }
  }
  return swpl_sb_store(&out);
}
/* ---- Python str method batch 2: swapcase, justify, expandtabs, is-checks, partition ---- */
static int swpl_decode_cp(const unsigned char *text,size_t len,size_t pos,uint32_t *cp,size_t *width){
  if(pos>=len)return 0;
  size_t w=swpl_utf8_codepoint_width(text+pos);
  if(!w||pos+w>len){*cp=text[pos];*width=1;return 1;}
  *width=w;
  if(w==1)*cp=text[pos];
  else if(w==2)*cp=((text[pos]&0x1f)<<6)|(text[pos+1]&0x3f);
  else if(w==3)*cp=((text[pos]&0x0f)<<12)|((text[pos+1]&0x3f)<<6)|(text[pos+2]&0x3f);
  else *cp=((text[pos]&0x07)<<18)|((text[pos+1]&0x3f)<<12)|((text[pos+2]&0x3f)<<6)|(text[pos+3]&0x3f);
  return 1;
}
static int swpl_sb_put_cp(SwplStrBuf *b,uint32_t cp){
  char tmp[4];size_t n;
  if(cp<0x80){tmp[0]=(char)cp;n=1;}
  else if(cp<0x800){tmp[0]=(char)(0xc0|(cp>>6));tmp[1]=(char)(0x80|(cp&0x3f));n=2;}
  else if(cp<0x10000){tmp[0]=(char)(0xe0|(cp>>12));tmp[1]=(char)(0x80|((cp>>6)&0x3f));tmp[2]=(char)(0x80|(cp&0x3f));n=3;}
  else{tmp[0]=(char)(0xf0|(cp>>18));tmp[1]=(char)(0x80|((cp>>12)&0x3f));tmp[2]=(char)(0x80|((cp>>6)&0x3f));tmp[3]=(char)(0x80|(cp&0x3f));n=4;}
  return swpl_sb_putn(b,tmp,n);
}
static int swpl_cp_space(uint32_t cp){
  if(cp<0x80)return swpl_py_ws((unsigned char)cp);
  return cp==0x85||cp==0xa0||cp==0x1680||(cp>=0x2000&&cp<=0x200a)||cp==0x2028||cp==0x2029||cp==0x202f||cp==0x205f||cp==0x3000;
}
static void swpl_cp_digit_kinds(uint32_t cp,int *dec,int *dig,int *num){
  *dec=0;*dig=0;*num=0;
  if(cp>='0'&&cp<='9'){*dec=*dig=*num=1;return;}
  if((cp>=0x660&&cp<=0x669)||(cp>=0x6f0&&cp<=0x6f9)||(cp>=0x7c0&&cp<=0x7c9)||(cp>=0x966&&cp<=0x96f)||(cp>=0x9e6&&cp<=0x9ef)||(cp>=0xa66&&cp<=0xa6f)||(cp>=0xae6&&cp<=0xaef)||(cp>=0xb66&&cp<=0xb6f)||(cp>=0xbe6&&cp<=0xbef)||(cp>=0xc66&&cp<=0xc6f)||(cp>=0xce6&&cp<=0xcef)||(cp>=0xd66&&cp<=0xd6f)||(cp>=0xde6&&cp<=0xdef)||(cp>=0xe50&&cp<=0xe59)||(cp>=0xed0&&cp<=0xed9)||(cp>=0xf20&&cp<=0xf29)||(cp>=0x1040&&cp<=0x1049)||(cp>=0x1090&&cp<=0x1099)||(cp>=0x17e0&&cp<=0x17e9)||(cp>=0x1810&&cp<=0x1819)||(cp>=0x1946&&cp<=0x194f)||(cp>=0x19d0&&cp<=0x19d9)||(cp>=0x1a80&&cp<=0x1a89)||(cp>=0x1a90&&cp<=0x1a99)||(cp>=0x1b50&&cp<=0x1b59)||(cp>=0x1bb0&&cp<=0x1bb9)||(cp>=0x1c40&&cp<=0x1c49)||(cp>=0x1c50&&cp<=0x1c59)||(cp>=0xa620&&cp<=0xa629)||(cp>=0xa8d0&&cp<=0xa8d9)||(cp>=0xa900&&cp<=0xa909)||(cp>=0xa9d0&&cp<=0xa9d9)||(cp>=0xa9f0&&cp<=0xa9f9)||(cp>=0xaa50&&cp<=0xaa59)||(cp>=0xabf0&&cp<=0xabf9)||(cp>=0xff10&&cp<=0xff19)){*dec=*dig=*num=1;return;}
  if(cp==0xb2||cp==0xb3||cp==0xb9||cp==0x2070||(cp>=0x2074&&cp<=0x2079)||(cp>=0x2080&&cp<=0x2089)){*dig=*num=1;return;}
  if((cp>=0xbc&&cp<=0xbe)||(cp>=0x2150&&cp<=0x215e)||(cp>=0x2160&&cp<=0x2188)||(cp>=0x2460&&cp<=0x249b)||(cp>=0x24ea&&cp<=0x24f4)||(cp>=0x3021&&cp<=0x3029)){*num=1;return;}
}
static int swpl_cp_upper(uint32_t cp){
  if(cp<0x80)return cp>='A'&&cp<='Z';
  return (cp>=0xc0&&cp<=0xd6)||(cp>=0xd8&&cp<=0xde)||(cp>=0x100&&cp<=0x12f&&((cp&1)==0))||(cp>=0x391&&cp<=0x3ab)||(cp>=0x410&&cp<=0x42f);
}
static int swpl_cp_lower(uint32_t cp){
  if(cp<0x80)return cp>='a'&&cp<='z';
  return (cp>=0xe0&&cp<=0xf6)||(cp>=0xf8&&cp<=0xff)||(cp>=0x101&&cp<=0x12f&&((cp&1)==1))||(cp>=0x3b1&&cp<=0x3cb)||(cp>=0x430&&cp<=0x44f)||cp>=0x1e00;
}
static int swpl_cp_alpha(uint32_t cp){
  if(cp<0x80)return isalpha((unsigned char)cp)!=0;
  if(cp==0xd7||cp==0xf7)return 0;
  if(swpl_cp_space(cp))return 0;
  if((cp>=0x2000&&cp<=0x206f)||(cp>=0x2190&&cp<=0x2bff)||(cp>=0x3000&&cp<=0x303f)||(cp>=0xfe00&&cp<=0xfe6f))return 0;
  int dec,dig,num;swpl_cp_digit_kinds(cp,&dec,&dig,&num);if(dec||dig||num)return 0;
  return 1;
}
static int swpl_cp_printable(uint32_t cp){
  if(cp==0x20)return 1;
  if(cp<0x20||(cp>=0x7f&&cp<0xa0))return 0;
  if((cp>=0xa1&&cp<=0xad)||cp==0x85||cp==0x1680||(cp>=0x2000&&cp<=0x200f)||(cp>=0x202a&&cp<=0x202e)||cp==0x2028||cp==0x2029||cp==0x202f||(cp>=0x2060&&cp<=0x2064)||cp==0x205f||cp==0x3000||cp==0xfeff)return (cp>=0xa1&&cp<=0xad);
  return 1;
}
int64_t swpl_str_swapcase_id(int64_t id){
  const unsigned char *text=(const unsigned char*)swpl_string_lookup(id);
  if(!text){swpl_exception_raise_named("TypeError","expected a string");return -1;}
  size_t len=strlen((const char*)text);
  char *copy=(char*)malloc(len+1);if(!copy){swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}
  for(size_t i=0;i<len;i++)copy[i]=(char)(isupper(text[i])?tolower(text[i]):(islower(text[i])?toupper(text[i]):text[i]));
  copy[len]='\0';return swpl_string_store_owned(copy);
}
int64_t swpl_str_justify_id(int64_t id,int64_t width,int64_t fill_id,int64_t mode){
  const char *text=swpl_string_lookup(id);
  if(!text){swpl_exception_raise_named("TypeError","expected a string");return -1;}
  const char *fill="0";size_t fill_bytes=1;
  if(mode!=3){
    fill=swpl_string_lookup(fill_id);
    if(!fill){swpl_exception_raise_named("TypeError","fill character must be a string");return -1;}
    size_t flen=strlen(fill);
    if(flen==0||swpl_cp_count(fill,0,flen)!=1){swpl_exception_raise_named("ValueError","fill character must be exactly one character long");return -1;}
    uint32_t fcp_dummy;size_t fw=0;swpl_decode_cp((const unsigned char*)fill,flen,0,&fcp_dummy,&fw);fill_bytes=fw;
  }
  size_t len=strlen(text);
  int64_t total=(int64_t)swpl_cp_count(text,0,len);
  if(width<=total)return id;
  int64_t pad=width-total;
  if(pad>(int64_t)(256*1024*1024)){swpl_exception_raise_named("OverflowError","padding too large");return -1;}
  int64_t left=0,right=0;
  size_t sign_len=0;
  if(mode==0){right=pad;}
  else if(mode==1){left=pad;}
  else if(mode==2){left=pad/2+((pad&width)&1);right=pad-left;}
  else{
    left=pad;
    if(len&&(text[0]=='+'||text[0]=='-')){sign_len=1;left=pad;}
  }
  SwplStrBuf out;memset(&out,0,sizeof(out));
  if(mode==3&&sign_len){
    if(!swpl_sb_putc(&out,text[0]))goto justify_fail;
    for(int64_t i=0;i<pad;i++)if(!swpl_sb_putc(&out,'0'))goto justify_fail;
    if(!swpl_sb_putn(&out,text+1,len-1))goto justify_fail;
  }else{
    for(int64_t i=0;i<left;i++)if(!swpl_sb_putn(&out,fill,fill_bytes))goto justify_fail;
    if(!swpl_sb_putn(&out,text,len))goto justify_fail;
    for(int64_t i=0;i<right;i++)if(!swpl_sb_putn(&out,fill,fill_bytes))goto justify_fail;
  }
  return swpl_sb_store(&out);
justify_fail:
  free(out.buf);
  if(!swpl_exception_pending())swpl_exception_raise_named("MemoryError","unable to build padded string");
  return -1;
}
int64_t swpl_str_expandtabs_id(int64_t id,int64_t tabsize){
  const char *text=swpl_string_lookup(id);
  if(!text){swpl_exception_raise_named("TypeError","expected a string");return -1;}
  size_t len=strlen(text);
  SwplStrBuf out;memset(&out,0,sizeof(out));
  size_t col=0;
  for(size_t i=0;i<len;i++){
    unsigned char c=(unsigned char)text[i];
    if(c=='\t'){
      if(tabsize>0){
        size_t pad=(size_t)(tabsize-((int64_t)(col%(size_t)tabsize)));
        for(size_t k=0;k<pad;k++)if(!swpl_sb_putc(&out,' '))goto expand_fail;
        col+=pad;
      }
    }else{
      if(!swpl_sb_putc(&out,(char)c))goto expand_fail;
      if((c&0xc0)!=0x80)col++;
      if(c=='\n'||c=='\r')col=0;
    }
  }
  return swpl_sb_store(&out);
expand_fail:
  free(out.buf);
  if(!swpl_exception_pending())swpl_exception_raise_named("MemoryError","unable to build expanded string");
  return -1;
}
int64_t swpl_str_pred_id(int64_t id,int64_t code){
  const unsigned char *text=(const unsigned char*)swpl_string_lookup(id);
  if(!text){swpl_exception_raise_named("TypeError","expected a string");return 0;}
  size_t len=strlen((const char*)text);
  if(len==0)return code==2||code==8;
  int all_alpha=1,all_alnum=1,all_ascii=1,all_dec=1,all_digit=1,all_num=1,all_space=1,all_print=1;
  int seen_cased=0,seen_upper=0,seen_lower=0,title_ok=1,prev_cased=0;
  int ident_ok=1,first=1;
  size_t pos=0;
  while(pos<len){
    uint32_t cp;size_t w;swpl_decode_cp(text,len,pos,&cp,&w);pos+=w;
    int dec,dig,num;swpl_cp_digit_kinds(cp,&dec,&dig,&num);
    int alpha=swpl_cp_alpha(cp);
    int upper=swpl_cp_upper(cp),lower=swpl_cp_lower(cp);
    int cased=(upper||lower);
    if(cp>=0x80)all_ascii=0;
    if(!alpha)all_alpha=0;
    if(!(alpha||dec||dig||num))all_alnum=0;
    if(!dec)all_dec=0;
    if(!dig)all_digit=0;
    if(!num)all_num=0;
    if(!swpl_cp_space(cp))all_space=0;
    if(!swpl_cp_printable(cp))all_print=0;
    if(cased){seen_cased=1;if(upper)seen_upper=1;if(lower)seen_lower=1;}
    if(cased){
      if(prev_cased&&!lower)title_ok=0;
      if(!prev_cased&&!upper)title_ok=0;
      prev_cased=1;
    }else prev_cased=0;
    if(first){if(!(alpha||cp=='_'))ident_ok=0;first=0;}
    else if(!(alpha||dec||dig||num||cp=='_'))ident_ok=0;
  }
  switch((int)code){
    case 0:return all_alnum;
    case 1:return all_alpha;
    case 2:return all_ascii;
    case 3:return all_dec;
    case 4:return all_digit;
    case 5:return ident_ok;
    case 6:return seen_cased&&!seen_upper;
    case 7:return all_num;
    case 8:return all_print;
    case 9:return all_space;
    case 10:return seen_cased&&title_ok;
    default:return seen_cased&&!seen_lower;
  }
}
void *swpl_str_partition_id(int64_t id,int64_t sep_id,int64_t reverse){
  const char *text=swpl_string_lookup(id),*sep=swpl_string_lookup(sep_id);
  if(!text||!sep){swpl_exception_raise_named("TypeError","partition expects str arguments");return NULL;}
  size_t sl=strlen(sep),len=strlen(text);
  if(!sl){swpl_exception_raise_named("ValueError","empty separator");return NULL;}
  SwplNativeList *parts=(SwplNativeList*)swpl_list_new();if(!parts)return NULL;
  const char *hit=NULL;
  if(!reverse)hit=strstr(text,sep);
  else{
    const char *scan=text;
    while((scan=strstr(scan,sep))!=NULL){hit=scan;scan+=sl;}
  }
  if(!hit){
    if(reverse){swpl_push_slice(parts,"",0);swpl_push_slice(parts,"",0);swpl_push_slice(parts,text,len);}
    else{swpl_push_slice(parts,text,len);swpl_push_slice(parts,"",0);swpl_push_slice(parts,"",0);}
    return parts;
  }
  swpl_push_slice(parts,text,(size_t)(hit-text));
  swpl_push_slice(parts,hit,sl);
  swpl_push_slice(parts,hit+sl,len-(size_t)(hit-text)-sl);
  return parts;
}
#if !defined(_WIN32)
/* ---- POSIX ERE regex with Python-style shorthand translation ---- */
static char *swpl_re_translate(const char *pattern){
  SwplStrBuf out;memset(&out,0,sizeof(out));
  size_t length=strlen(pattern);int in_class=0;
  for(size_t i=0;i<length;){
    char c=pattern[i];
    if(c=='\\'){
      char next=i+1<length?pattern[i+1]:'\0';
      if(!next){if(!swpl_sb_putc(&out,'\\'))goto fail;break;}
      const char *expand=NULL;char single='\0';int literal=0;
      switch(next){
        case 'd':expand=in_class?"0-9":"[0-9]";break;
        case 's':expand=in_class?" \t\n\r\f\v":"[ \t\n\r\f\v]";break;
        case 'w':expand=in_class?"A-Za-z0-9_":"[A-Za-z0-9_]";break;
        case 'D':if(in_class)goto unsupported;expand="[^0-9]";break;
        case 'S':if(in_class)goto unsupported;expand="[^ \t\n\r\f\v]";break;
        case 'W':if(in_class)goto unsupported;expand="[^A-Za-z0-9_]";break;
        case 'n':single='\n';literal=1;break;
        case 't':single='\t';literal=1;break;
        case 'r':single='\r';literal=1;break;
        case 'f':single='\f';literal=1;break;
        case 'v':single='\v';literal=1;break;
        case 'a':single='\a';literal=1;break;
        default:break;
      }
      if(expand){if(!swpl_sb_puts(&out,expand))goto fail;}
      else if(literal){if(!swpl_sb_putc(&out,single))goto fail;}
      else{if(!swpl_sb_putc(&out,'\\')||!swpl_sb_putc(&out,next))goto fail;}
      i+=2;continue;
    }
    if(!in_class&&c=='('&&i+1<length&&pattern[i+1]=='?'){
      if(i+2<length&&pattern[i+2]==':'){if(!swpl_sb_putc(&out,'('))goto fail;i+=3;continue;}
      if(i+3<length&&pattern[i+2]=='P'&&pattern[i+3]=='<'){
        const char *close=strchr(pattern+i+4,'>');
        if(!close)goto unsupported;
        if(!swpl_sb_putc(&out,'('))goto fail;
        i=(size_t)(close-pattern)+1;continue;
      }
      goto unsupported;
    }
    if(!in_class&&c=='['){
      in_class=1;
      if(!swpl_sb_putc(&out,c))goto fail;
      i++;
      if(i<length&&pattern[i]=='^'){if(!swpl_sb_putc(&out,'^'))goto fail;i++;}
      if(i<length&&pattern[i]==']'){if(!swpl_sb_putc(&out,']'))goto fail;i++;}
      continue;
    }
    if(in_class&&c==']')in_class=0;
    if(!swpl_sb_putc(&out,c))goto fail;
    i++;
  }
  if(!out.buf){if(!swpl_sb_putc(&out,'\0'))goto fail;out.len=0;out.buf[0]='\0';}
  return out.buf;
  unsupported:
  swpl_exception_raise_named("ValueError","unsupported regex construct (lookahead/lookbehind or negated shorthand inside a character class)");
  fail:
  free(out.buf);return NULL;
}
static int swpl_re_compile(regex_t *compiled,const char *pattern){
  char *translated=swpl_re_translate(pattern);
  if(!translated)return 0;
  int rc=regcomp(compiled,translated,REG_EXTENDED);
  free(translated);
  if(rc){swpl_exception_raise_named("ValueError","invalid regular expression pattern");return 0;}
  return 1;
}
static int swpl_re_mmatch(regex_t *compiled,const char *text,size_t offset,size_t nmatch,regmatch_t *pmatch){
  int rc=regexec(compiled,text+offset,nmatch,pmatch,offset?REG_NOTBOL:0);
  if(rc==REG_NOMATCH)return 0;
  if(rc){swpl_exception_raise_named("RuntimeError","regexec failed");return -1;}
  for(size_t i=0;i<nmatch;i++)if(pmatch[i].rm_so>=0){pmatch[i].rm_so+=(regoff_t)offset;pmatch[i].rm_eo+=(regoff_t)offset;}
  return 1;
}
/* Bounded-window match for iterative scans (find_all/split/sub).
 * glibc regexec on a long suffix costs O(remaining) per call, which
 * makes repeated searching quadratic (measured: 240k matches over
 * 2.8MB took 10.3s unwindowed vs 0.11s with an 8KB window). Search a
 * copied window first; fall back to the full suffix when the window
 * has no match or the match touches the window end (it may extend
 * beyond, or a longer match may start earlier and cross the end). */
#define SWPL_RE_WINDOW 512
static int swpl_re_mmatch_bounded(regex_t *compiled,const char *text,size_t offset,size_t length,size_t nmatch,regmatch_t *pmatch,char *window){
  if(length-offset<=SWPL_RE_WINDOW)return swpl_re_mmatch(compiled,text,offset,nmatch,pmatch);
  memcpy(window,text+offset,SWPL_RE_WINDOW);window[SWPL_RE_WINDOW]='\0';
  int rc=regexec(compiled,window,nmatch,pmatch,offset?REG_NOTBOL:0);
  if(rc==REG_NOMATCH)return swpl_re_mmatch(compiled,text,offset,nmatch,pmatch);
  if(rc){swpl_exception_raise_named("RuntimeError","regexec failed");return -1;}
  if((size_t)pmatch[0].rm_eo>=SWPL_RE_WINDOW)return swpl_re_mmatch(compiled,text,offset,nmatch,pmatch);
  for(size_t i=0;i<nmatch;i++)if(pmatch[i].rm_so>=0){pmatch[i].rm_so+=(regoff_t)offset;pmatch[i].rm_eo+=(regoff_t)offset;}
  return 1;
}
static int swpl_re_setup(regex_t *compiled,int64_t pattern_id,int64_t text_id,const char **pattern,const char **text){
  *pattern=swpl_string_lookup(pattern_id);*text=swpl_string_lookup(text_id);
  if(!*pattern||!*text){swpl_exception_raise_named("ValueError","regex expects valid pattern and text strings");return 0;}
  return swpl_re_compile(compiled,*pattern);
}
int64_t swpl_re_search(int64_t pattern_id,int64_t text_id){
  regex_t compiled;const char *pattern,*text;
  if(!swpl_re_setup(&compiled,pattern_id,text_id,&pattern,&text))return 0;
  regmatch_t match[1];int found=swpl_re_mmatch(&compiled,text,0,1,match);regfree(&compiled);
  return found==1;
}
int64_t swpl_re_match(int64_t pattern_id,int64_t text_id){
  regex_t compiled;const char *pattern,*text;
  if(!swpl_re_setup(&compiled,pattern_id,text_id,&pattern,&text))return 0;
  regmatch_t match[1];int found=swpl_re_mmatch(&compiled,text,0,1,match);regfree(&compiled);
  return found==1&&match[0].rm_so==0;
}
int64_t swpl_re_fullmatch(int64_t pattern_id,int64_t text_id){
  regex_t compiled;const char *pattern,*text;
  if(!swpl_re_setup(&compiled,pattern_id,text_id,&pattern,&text))return 0;
  regmatch_t match[1];int found=swpl_re_mmatch(&compiled,text,0,1,match);size_t length=strlen(text);regfree(&compiled);
  return found==1&&match[0].rm_so==0&&(size_t)match[0].rm_eo==length;
}
int64_t swpl_re_find(int64_t pattern_id,int64_t text_id){
  regex_t compiled;const char *pattern,*text;
  if(!swpl_re_setup(&compiled,pattern_id,text_id,&pattern,&text))return -1;
  regmatch_t match[1];int found=swpl_re_mmatch(&compiled,text,0,1,match);regfree(&compiled);
  if(found!=1)return swpl_store_slice("",0);
  return swpl_store_slice(text+match[0].rm_so,(size_t)(match[0].rm_eo-match[0].rm_so));
}
void *swpl_re_groups(int64_t pattern_id,int64_t text_id){
  regex_t compiled;const char *pattern,*text;
  void *list=swpl_list_new();if(!list)return NULL;
  if(!swpl_re_setup(&compiled,pattern_id,text_id,&pattern,&text))return list;
  size_t nmatch=compiled.re_nsub+1;
  regmatch_t *pmatch=(regmatch_t*)calloc(nmatch,sizeof(*pmatch));
  if(!pmatch){regfree(&compiled);swpl_exception_raise_named("MemoryError","unable to allocate regex groups");return list;}
  int found=swpl_re_mmatch(&compiled,text,0,nmatch,pmatch);regfree(&compiled);
  if(found==1){
    for(size_t i=0;i<nmatch;i++){
      int64_t id=pmatch[i].rm_so>=0?swpl_store_slice(text+pmatch[i].rm_so,(size_t)(pmatch[i].rm_eo-pmatch[i].rm_so)):swpl_store_slice("",0);
      if(id>=0)swpl_list_push(list,id);
      if(swpl_exception_pending())break;
    }
  }
  free(pmatch);return list;
}
void *swpl_re_find_all(int64_t pattern_id,int64_t text_id){
  regex_t compiled;const char *pattern,*text;
  void *list=swpl_list_new();if(!list)return NULL;
  if(!swpl_re_setup(&compiled,pattern_id,text_id,&pattern,&text))return list;
  char *window=(char*)malloc(SWPL_RE_WINDOW+1);if(!window){regfree(&compiled);swpl_exception_raise_named("MemoryError","unable to allocate regex window");return list;}
  size_t length=strlen(text),offset=0;
  while(offset<=length){
    regmatch_t match[1];int found=swpl_re_mmatch_bounded(&compiled,text,offset,length,1,match,window);
    if(found!=1)break;
    int64_t id=swpl_store_slice(text+match[0].rm_so,(size_t)(match[0].rm_eo-match[0].rm_so));
    if(id>=0)swpl_list_push(list,id);
    if(swpl_exception_pending())break;
    offset=(size_t)match[0].rm_eo;
    if(match[0].rm_eo==match[0].rm_so){if(offset>=length)break;offset++;}
  }
  free(window);regfree(&compiled);return list;
}
void *swpl_re_split(int64_t pattern_id,int64_t text_id){
  regex_t compiled;const char *pattern,*text;
  void *list=swpl_list_new();if(!list)return NULL;
  if(!swpl_re_setup(&compiled,pattern_id,text_id,&pattern,&text))return list;
  char *window=(char*)malloc(SWPL_RE_WINDOW+1);if(!window){regfree(&compiled);swpl_exception_raise_named("MemoryError","unable to allocate regex window");return list;}
  size_t length=strlen(text),offset=0,last=0;
  while(offset<=length){
    regmatch_t match[1];int found=swpl_re_mmatch_bounded(&compiled,text,offset,length,1,match,window);
    if(found!=1)break;
    int64_t id=swpl_store_slice(text+last,(size_t)match[0].rm_so-last);
    if(id>=0)swpl_list_push(list,id);
    if(swpl_exception_pending())break;
    last=(size_t)match[0].rm_eo;offset=last;
    if(match[0].rm_eo==match[0].rm_so){if(offset>=length){last=length;offset=length+1;break;}offset++;}
  }
  free(window);regfree(&compiled);
  if(!swpl_exception_pending()){
    int64_t id=swpl_store_slice(text+last,length-last);
    if(id>=0)swpl_list_push(list,id);
  }
  return list;
}
int64_t swpl_re_sub(int64_t pattern_id,int64_t text_id,int64_t replacement_id){
  regex_t compiled;const char *pattern,*text,*replacement;
  if(!swpl_re_setup(&compiled,pattern_id,text_id,&pattern,&text))return -1;
  replacement=swpl_string_lookup(replacement_id);
  if(!replacement){regfree(&compiled);swpl_exception_raise_named("ValueError","regex replacement expects a valid string");return -1;}
  size_t nmatch=compiled.re_nsub+1;
  regmatch_t *pmatch=(regmatch_t*)calloc(nmatch,sizeof(*pmatch));
  if(!pmatch){regfree(&compiled);swpl_exception_raise_named("MemoryError","unable to allocate regex groups");return -1;}
  char *window=(char*)malloc(SWPL_RE_WINDOW+1);if(!window){free(pmatch);regfree(&compiled);swpl_exception_raise_named("MemoryError","unable to allocate regex window");return -1;}
  SwplStrBuf out;memset(&out,0,sizeof(out));
  size_t length=strlen(text),offset=0,last=0;int ok=1;
  while(offset<=length){
    int found=swpl_re_mmatch_bounded(&compiled,text,offset,length,nmatch,pmatch,window);
    if(found!=1)break;
    if(!swpl_sb_putn(&out,text+last,(size_t)pmatch[0].rm_so-last))goto done;
    for(size_t i=0;replacement[i]&&ok;i++){
      if(replacement[i]=='\\'&&replacement[i+1]){
        char esc=replacement[++i];
        if(esc=='\\'){ok=swpl_sb_putc(&out,'\\');}
        else if(esc>='0'&&esc<='9'){
          size_t group=(size_t)(esc-'0');
          if(group<nmatch&&pmatch[group].rm_so>=0)ok=swpl_sb_putn(&out,text+pmatch[group].rm_so,(size_t)(pmatch[group].rm_eo-pmatch[group].rm_so));
        } else ok=swpl_sb_putc(&out,esc);
      }else ok=swpl_sb_putc(&out,replacement[i]);
    }
    if(!ok)goto done;
    last=(size_t)pmatch[0].rm_eo;offset=last;
    if(pmatch[0].rm_eo==pmatch[0].rm_so){
      if(offset>=length)break;
      if(!swpl_sb_putc(&out,text[offset]))goto done;
      last=offset+1;offset++;
    }
  }
  if(ok)ok=swpl_sb_putn(&out,text+last,length-last);
  done:
  free(window);regfree(&compiled);
  if(ok&&!swpl_exception_pending()){int64_t result=swpl_sb_store(&out);free(pmatch);return result;}
  free(out.buf);free(pmatch);return -1;
}
int64_t swpl_re_escape(int64_t text_id){
  const char *text=swpl_string_lookup(text_id);
  if(!text){swpl_exception_raise_named("ValueError","regex escape expects a valid string");return -1;}
  SwplStrBuf out;memset(&out,0,sizeof(out));
  for(size_t i=0;text[i];i++){
    if(strchr(".[]{}()|+*?^$\\",text[i])){if(!swpl_sb_putc(&out,'\\')){free(out.buf);return -1;}}
    if(!swpl_sb_putc(&out,text[i])){free(out.buf);return -1;}
  }
  return swpl_sb_store(&out);
}
#else
int64_t swpl_re_search(int64_t a,int64_t b){(void)a;(void)b;swpl_exception_raise_named("RuntimeError","regex support requires a POSIX regex implementation");return 0;}
int64_t swpl_re_match(int64_t a,int64_t b){(void)a;(void)b;swpl_exception_raise_named("RuntimeError","regex support requires a POSIX regex implementation");return 0;}
int64_t swpl_re_fullmatch(int64_t a,int64_t b){(void)a;(void)b;swpl_exception_raise_named("RuntimeError","regex support requires a POSIX regex implementation");return 0;}
int64_t swpl_re_find(int64_t a,int64_t b){(void)a;(void)b;swpl_exception_raise_named("RuntimeError","regex support requires a POSIX regex implementation");return -1;}
void *swpl_re_find_all(int64_t a,int64_t b){(void)a;(void)b;swpl_exception_raise_named("RuntimeError","regex support requires a POSIX regex implementation");return NULL;}
void *swpl_re_groups(int64_t a,int64_t b){(void)a;(void)b;swpl_exception_raise_named("RuntimeError","regex support requires a POSIX regex implementation");return NULL;}
int64_t swpl_re_sub(int64_t a,int64_t b,int64_t c){(void)a;(void)b;(void)c;swpl_exception_raise_named("RuntimeError","regex support requires a POSIX regex implementation");return -1;}
void *swpl_re_split(int64_t a,int64_t b){(void)a;(void)b;swpl_exception_raise_named("RuntimeError","regex support requires a POSIX regex implementation");return NULL;}
int64_t swpl_re_escape(int64_t a){(void)a;swpl_exception_raise_named("RuntimeError","regex support requires a POSIX regex implementation");return -1;}
#endif
/* ---- JSON parse/encode over tagged dynamic values ---- */
typedef struct SwplJsonParser { const char *p,*start; int depth; } SwplJsonParser;
static int64_t swpl_json_fail(SwplJsonParser *parser){
  if(!swpl_exception_pending()){
    char message[96];
    snprintf(message,sizeof(message),"invalid JSON at offset %zu",(size_t)(parser->p-parser->start));
    swpl_exception_raise_named("ValueError",message);
  }
  return 0;
}
static void swpl_json_skip(SwplJsonParser *parser){while(*parser->p==' '||*parser->p=='\t'||*parser->p=='\n'||*parser->p=='\r')parser->p++;}
static int swpl_json_append_utf8(SwplStrBuf *out,uint32_t cp){
  char bytes[4];int count=0;
  if(cp<0x80){bytes[count++]=(char)cp;}
  else if(cp<0x800){bytes[count++]=(char)(0xc0|(cp>>6));bytes[count++]=(char)(0x80|(cp&0x3f));}
  else if(cp<0x10000){bytes[count++]=(char)(0xe0|(cp>>12));bytes[count++]=(char)(0x80|((cp>>6)&0x3f));bytes[count++]=(char)(0x80|(cp&0x3f));}
  else{bytes[count++]=(char)(0xf0|(cp>>18));bytes[count++]=(char)(0x80|((cp>>12)&0x3f));bytes[count++]=(char)(0x80|((cp>>6)&0x3f));bytes[count++]=(char)(0x80|(cp&0x3f));}
  return swpl_sb_putn(out,bytes,(size_t)count);
}
static int swpl_json_hex4(SwplJsonParser *parser,uint32_t *value){
  uint32_t result=0;
  for(int i=0;i<4;i++){
    char c=*parser->p;uint32_t digit;
    if(c>='0'&&c<='9')digit=(uint32_t)(c-'0');
    else if(c>='a'&&c<='f')digit=(uint32_t)(c-'a'+10);
    else if(c>='A'&&c<='F')digit=(uint32_t)(c-'A'+10);
    else return 0;
    result=(result<<4)|digit;parser->p++;
  }
  *value=result;return 1;
}
static int swpl_json_parse_string(SwplJsonParser *parser,SwplStrBuf *out){
  if(*parser->p!='"')return 0;
  parser->p++;
  /* Plain runs are copied in one bulk putn between escapes/end instead of a
   * bounds-checked putc per byte; semantics (control-char rejection) stay. */
  const char *seg=parser->p;
  for(;;){
    unsigned char c=(unsigned char)*parser->p;
    if(c=='\0')return 0;
    if(c=='"'){
      if(!swpl_sb_putn(out,seg,(size_t)(parser->p-seg)))return 0;
      parser->p++;return 1;
    }
    if(c=='\\'){
      if(!swpl_sb_putn(out,seg,(size_t)(parser->p-seg)))return 0;
      parser->p++;char esc=*parser->p;
      if(!esc)return 0;
      parser->p++;
      char simple='\0';
      switch(esc){
        case '"':simple='"';break;
        case '\\':simple='\\';break;
        case '/':simple='/';break;
        case 'b':simple='\b';break;
        case 'f':simple='\f';break;
        case 'n':simple='\n';break;
        case 'r':simple='\r';break;
        case 't':simple='\t';break;
        case 'u':{
          uint32_t cp;
          if(!swpl_json_hex4(parser,&cp))return 0;
          if(cp>=0xd800&&cp<=0xdbff){
            if(parser->p[0]!='\\'||parser->p[1]!='u')return 0;
            parser->p+=2;uint32_t low;
            if(!swpl_json_hex4(parser,&low)||low<0xdc00||low>0xdfff)return 0;
            cp=0x10000+((cp-0xd800)<<10)+(low-0xdc00);
          }else if(cp>=0xdc00&&cp<=0xdfff)return 0;
          if(!swpl_json_append_utf8(out,cp))return 0;
          seg=parser->p;
          continue;
        }
        default:return 0;
      }
      if(!swpl_sb_putc(out,simple))return 0;
      seg=parser->p;
      continue;
    }
    if(c<0x20)return 0;
    parser->p++;
  }
}
/* Fast path for plain strings (the overwhelmingly common case: keys,
 * names, tags): one scan, then intern the slice directly — no StrBuf
 * malloc/free per token. Anything with escapes falls back to the
 * generic parser above with identical validation. */
static int swpl_json_parse_string_id(SwplJsonParser *parser,int64_t *out_id){
  if(*parser->p!='"')return 0;
  const char *seg=parser->p+1,*scan=seg;
  while(*scan&&*scan!='"'&&*scan!='\\'&&(unsigned char)*scan>=0x20)scan++;
  if(*scan=='"'){
    int64_t id=swpl_string_store_borrowed_len(seg,(size_t)(scan-seg));
    if(id<0)return 0;
    *out_id=id;parser->p=scan+1;return 1;
  }
  SwplStrBuf text;memset(&text,0,sizeof(text));
  if(!swpl_json_parse_string(parser,&text)){free(text.buf);return 0;}
  int64_t id=swpl_sb_store(&text);
  if(id<0)return 0;
  *out_id=id;return 1;
}
static int64_t swpl_json_parse_value(SwplJsonParser *parser);
static int64_t swpl_json_parse_number(SwplJsonParser *parser){
  const char *start=parser->p;char *end=NULL;int floating=0;
  const char *token_end=start;
  for(const char *scan=start;*scan&&(isdigit((unsigned char)*scan)||*scan=='-'||*scan=='+'||*scan=='.'||*scan=='e'||*scan=='E');scan++){
    if(*scan=='.'||*scan=='e'||*scan=='E')floating=1;
    token_end=scan+1;
  }
  if(!floating){
    /* Manual integer accumulate (strtoll measured far slower per
     * token); non-digit tokens and overflow keep legacy fallbacks. */
    const char *q=start;int negative=0;
    if(*q=='-'||*q=='+'){negative=*q=='-';q++;}
    if(q<token_end){
      const uint64_t limit=negative?((uint64_t)INT64_MAX+1):(uint64_t)INT64_MAX;
      uint64_t mag=0;int pure=1,overflow=0;
      for(const char *d=q;d<token_end;d++){
        unsigned char ch=(unsigned char)*d;
        if(ch<'0'||ch>'9'){pure=0;break;}
        uint64_t digit=(uint64_t)(ch-'0');
        if(mag>(limit-digit)/10){overflow=1;break;}
        mag=mag*10+digit;
      }
      if(pure&&overflow){
        /* Beyond int64 range: legacy strtoll ERANGE path yielded float. */
        double fallback=strtod(start,NULL);int64_t bits;memcpy(&bits,&fallback,sizeof(bits));
        parser->p=token_end;return swpl_any_box(SWPL_ANY_FLOAT,bits);
      }
      if(pure){
        parser->p=token_end;
        if(negative&&mag==limit)return swpl_any_box(SWPL_ANY_INT,INT64_MIN);
        return swpl_any_box(SWPL_ANY_INT,negative?-(int64_t)mag:(int64_t)mag);
      }
    }
  }
  if(floating){
    double value=strtod(start,&end);
    if(end==start||*end=='e'||*end=='E')return swpl_json_fail(parser);
    parser->p=end;int64_t bits;memcpy(&bits,&value,sizeof(bits));
    return swpl_any_box(SWPL_ANY_FLOAT,bits);
  }
  errno=0;
  long long value=strtoll(start,&end,10);
  if(end==start||(*end&&(*end=='.'||*end=='e'||*end=='E')))return swpl_json_fail(parser);
  parser->p=end;
  if(errno==ERANGE){
    double fallback=strtod(start,NULL);int64_t bits;memcpy(&bits,&fallback,sizeof(bits));
    return swpl_any_box(SWPL_ANY_FLOAT,bits);
  }
  return swpl_any_box(SWPL_ANY_INT,(int64_t)value);
}
static int64_t swpl_json_parse_array(SwplJsonParser *parser){
  parser->p++;
  void *list=swpl_list_new();if(!list)return 0;
  swpl_json_skip(parser);
  if(*parser->p==']'){parser->p++;return swpl_any_box_trusted(SWPL_ANY_LIST,(int64_t)(uintptr_t)list);}
  for(;;){
    int64_t value=swpl_json_parse_value(parser);
    if(!value)return 0;
    swpl_list_push(list,value);
    if(swpl_exception_pending())return 0;
    swpl_json_skip(parser);
    if(*parser->p==','){parser->p++;continue;}
    if(*parser->p==']'){parser->p++;break;}
    return swpl_json_fail(parser);
  }
  return swpl_any_box_trusted(SWPL_ANY_LIST,(int64_t)(uintptr_t)list);
}
static int64_t swpl_json_parse_object(SwplJsonParser *parser){
  parser->p++;
  void *map=swpl_map_new();if(!map)return 0;
  swpl_json_skip(parser);
  if(*parser->p=='}'){parser->p++;return swpl_any_box_trusted(SWPL_ANY_MAP,(int64_t)(uintptr_t)map);}
  for(;;){
    swpl_json_skip(parser);
    int64_t key_id=-1;
    if(!swpl_json_parse_string_id(parser,&key_id))return swpl_json_fail(parser);
    swpl_json_skip(parser);
    if(*parser->p!=':')return swpl_json_fail(parser);
    parser->p++;
    int64_t value=swpl_json_parse_value(parser);
    if(!value)return 0;
    swpl_map_set_str(map,key_id,value);
    if(swpl_exception_pending())return 0;
    swpl_json_skip(parser);
    if(*parser->p==','){parser->p++;continue;}
    if(*parser->p=='}'){parser->p++;break;}
    return swpl_json_fail(parser);
  }
  return swpl_any_box_trusted(SWPL_ANY_MAP,(int64_t)(uintptr_t)map);
}
static int64_t swpl_json_parse_value(SwplJsonParser *parser){
  swpl_json_skip(parser);
  if(parser->depth>512)return swpl_json_fail(parser);
  char c=*parser->p;
  if(c=='{'){parser->depth++;int64_t value=swpl_json_parse_object(parser);parser->depth--;return value;}
  if(c=='['){parser->depth++;int64_t value=swpl_json_parse_array(parser);parser->depth--;return value;}
  if(c=='"'){
    int64_t id=-1;
    if(!swpl_json_parse_string_id(parser,&id))return swpl_json_fail(parser);
    return swpl_any_box_trusted(SWPL_ANY_STR,id);
  }
  if(c=='t'&&strncmp(parser->p,"true",4)==0){parser->p+=4;return swpl_any_box(SWPL_ANY_BOOL,1);}
  if(c=='f'&&strncmp(parser->p,"false",5)==0){parser->p+=5;return swpl_any_box(SWPL_ANY_BOOL,0);}
  if(c=='n'&&strncmp(parser->p,"null",4)==0){parser->p+=4;return swpl_any_box(SWPL_ANY_NONE,0);}
  if(c=='-'||(c>='0'&&c<='9'))return swpl_json_parse_number(parser);
  return swpl_json_fail(parser);
}
int64_t swpl_json_parse(int64_t text_id){
  const char *text=swpl_string_lookup(text_id);
  if(!text){swpl_exception_raise_named("ValueError","JSON input expects a valid string");return 0;}
  SwplJsonParser parser;parser.p=text;parser.start=text;parser.depth=0;
  int64_t value=swpl_json_parse_value(&parser);
  if(!value)return 0;
  swpl_json_skip(&parser);
  if(*parser.p!='\0')return swpl_json_fail(&parser);
  return value;
}
static int swpl_json_dump_string(SwplStrBuf *out,const char *text){
  if(!swpl_sb_putc(out,'"'))return 0;
  /* Bulk-copy plain runs; only bytes needing an escape flush the segment. */
  const unsigned char *p=(const unsigned char*)text;
  const unsigned char *seg=p;
  for(;*p;p++){
    unsigned char c=*p;
    const char *escape=NULL;
    switch(c){
      case '"':escape="\\\"";break;
      case '\\':escape="\\\\";break;
      case '\b':escape="\\b";break;
      case '\f':escape="\\f";break;
      case '\n':escape="\\n";break;
      case '\r':escape="\\r";break;
      case '\t':escape="\\t";break;
      default:
        if(c<0x20){
          if(!swpl_sb_putn(out,(const char*)seg,(size_t)(p-seg)))return 0;
          char encoded[8];snprintf(encoded,sizeof(encoded),"\\u%04x",c);
          if(!swpl_sb_puts(out,encoded))return 0;
          seg=p+1;
        }
        continue;
    }
    if(!swpl_sb_putn(out,(const char*)seg,(size_t)(p-seg)))return 0;
    if(!swpl_sb_puts(out,escape))return 0;
    seg=p+1;
  }
  if(!swpl_sb_putn(out,(const char*)seg,(size_t)(p-seg)))return 0;
  return swpl_sb_putc(out,'"');
}
static int swpl_json_newline_indent(SwplStrBuf *out,int64_t indent,int level){
  if(indent<=0)return 1;
  if(!swpl_sb_putc(out,'\n'))return 0;
  for(int64_t i=0;i<indent*level;i++)if(!swpl_sb_putc(out,' '))return 0;
  return 1;
}
static int swpl_json_dump_value(SwplStrBuf *out,int64_t boxed,int64_t indent,int level);
static int swpl_json_dump_value(SwplStrBuf *out,int64_t boxed,int64_t indent,int level){
  SwplAnyValue *value=swpl_require_any(boxed);
  if(!value)return 0;
  char number[64];
  switch(value->tag){
    case SWPL_ANY_INT:
      snprintf(number,sizeof(number),"%" PRId64,value->payload);
      return swpl_sb_puts(out,number);
    case SWPL_ANY_BOOL:
      return swpl_sb_puts(out,value->payload?"true":"false");
    case SWPL_ANY_NONE:
      return swpl_sb_puts(out,"null");
    case SWPL_ANY_FLOAT:{
      double parsed;memcpy(&parsed,&value->payload,sizeof(parsed));
      if(!isfinite(parsed)){swpl_exception_raise_named("ValueError","cannot encode a non-finite float as JSON");return 0;}
      snprintf(number,sizeof(number),"%.15g",parsed);
      if(!strpbrk(number,".eE"))snprintf(number+strlen(number),sizeof(number)-strlen(number),".0");
      return swpl_sb_puts(out,number);
    }
    case SWPL_ANY_STR:{
      const char *text=swpl_string_lookup(value->payload);
      if(!text){swpl_exception_raise_named("TypeError","JSON string value is invalid");return 0;}
      return swpl_json_dump_string(out,text);
    }
    case SWPL_ANY_LIST:{
      SwplNativeList *list=swpl_find_native_list((const void*)(uintptr_t)(uint64_t)value->payload);
      if(!list){swpl_exception_raise_named("TypeError","JSON list value is invalid");return 0;}
      if(!swpl_sb_putc(out,'['))return 0;
      for(size_t i=0;i<list->len;i++){
        if(i&&!swpl_sb_putc(out,','))return 0;
        if(indent>0&&!swpl_json_newline_indent(out,indent,level+1))return 0;
        if(!swpl_json_dump_value(out,list->items[i],indent,level+1))return 0;
      }
      if(indent>0&&list->len&&!swpl_json_newline_indent(out,indent,level))return 0;
      return swpl_sb_putc(out,']');
    }
    case SWPL_ANY_MAP:{
      SwplNativeMap *map=swpl_find_native_map((const void*)(uintptr_t)(uint64_t)value->payload);
      if(!map){swpl_exception_raise_named("TypeError","JSON map value is invalid");return 0;}
      if(!swpl_sb_putc(out,'{'))return 0;
      size_t emitted=0;
      for(size_t i=0;i<map->cap;i++){
        SwplMapEntry *entry=&map->entries[i];
        if(!entry->used)continue;
        if(emitted&&!swpl_sb_putc(out,','))return 0;
        if(indent>0&&!swpl_json_newline_indent(out,indent,level+1))return 0;
        if(map->key_kind==2){
          const char *key=swpl_string_lookup(entry->key);
          if(!key){swpl_exception_raise_named("TypeError","JSON object key is invalid");return 0;}
          if(!swpl_json_dump_string(out,key))return 0;
        }else{
          snprintf(number,sizeof(number),"%" PRId64,entry->key);
          if(!swpl_sb_putc(out,'"')||!swpl_sb_puts(out,number)||!swpl_sb_putc(out,'"'))return 0;
        }
        if(!swpl_sb_puts(out,indent>0?": ":":"))return 0;
        if(!swpl_json_dump_value(out,entry->value,indent,level+1))return 0;
        emitted++;
      }
      if(indent>0&&emitted&&!swpl_json_newline_indent(out,indent,level))return 0;
      return swpl_sb_putc(out,'}');
    }
    default:
      swpl_exception_raise_named("TypeError","value cannot be encoded as JSON");
      return 0;
  }
}
static int64_t swpl_json_dump_impl(int64_t boxed,int64_t indent){
  SwplStrBuf out;memset(&out,0,sizeof(out));
  if(indent<0){swpl_exception_raise_named("ValueError","JSON indent must be non-negative");return -1;}
  if(indent>16)indent=16;
  if(!swpl_json_dump_value(&out,boxed,indent,0)){free(out.buf);return -1;}
  return swpl_sb_store(&out);
}
int64_t swpl_json_dump(int64_t value){return swpl_json_dump_impl(value,0);}
int64_t swpl_json_dump_indent(int64_t value,int64_t indent){return swpl_json_dump_impl(value,indent);}
int64_t swpl_json_type_of(int64_t value){
  SwplAnyValue *any=swpl_require_any(value);
  if(!any)return -1;
  const char *name="any";
  switch(any->tag){
    case SWPL_ANY_INT:name="int";break;
    case SWPL_ANY_FLOAT:name="float";break;
    case SWPL_ANY_BOOL:name="bool";break;
    case SWPL_ANY_STR:name="str";break;
    case SWPL_ANY_NONE:name="none";break;
    case SWPL_ANY_LIST:name="list";break;
    case SWPL_ANY_MAP:name="map";break;
    case SWPL_ANY_OBJECT:name="object";break;
    default:name="any";break;
  }
  return swpl_store_slice(name,strlen(name));
}
int64_t swpl_bytes_to_str(void *data){
  SwplNativeList *bytes=swpl_find_native_list(data);
  if(!bytes){swpl_exception_raise_named("TypeError","bytes_to_str expects a native byte list");return -1;}
  if(bytes->len>SIZE_MAX-1){swpl_exception_raise_named("OverflowError","byte list too large to decode");return -1;}
  char *text=(char*)malloc(bytes->len+1);
  if(!text){swpl_exception_raise_named("MemoryError","unable to allocate decoded string");return -1;}
  for(size_t i=0;i<bytes->len;i++){
    int64_t value=bytes->items[i];
    if(value<0||value>255){free(text);swpl_exception_raise_named("ValueError","byte values must be in 0..255");return -1;}
    text[i]=(char)value;
  }
  text[bytes->len]='\0';
  return swpl_string_store_owned(text);
}
void *swpl_str_to_bytes(int64_t text_id){
  const char *text=swpl_string_lookup(text_id);
  void *list=swpl_list_new();
  if(!list)return NULL;
  if(!text){swpl_exception_raise_named("ValueError","str_to_bytes expects a valid string");return list;}
  for(size_t i=0;text[i];i++){
    swpl_list_push(list,(int64_t)(unsigned char)text[i]);
    if(swpl_exception_pending())return list;
  }
  return list;
}
/* Lossy UTF-8 decode for display/text views of binary data: every invalid
   byte (and every NUL, which SWPL strings cannot contain) becomes U+FFFD.
   The raw bytes themselves stay available losslessly as List<int>. */
int64_t swpl_bytes_to_str_lossy(void *data){
  SwplNativeList *bytes=swpl_find_native_list(data);
  if(!bytes){swpl_exception_raise_named("TypeError","bytes_to_str_lossy expects a native byte list");return -1;}
  if(bytes->len>SIZE_MAX/3-1){swpl_exception_raise_named("OverflowError","byte list too large to decode");return -1;}
  char *out=(char*)malloc(bytes->len*3+1);
  if(!out){swpl_exception_raise_named("MemoryError","unable to allocate decoded string");return -1;}
  size_t o=0;
  for(size_t i=0;i<bytes->len;){
    uint32_t c=(uint8_t)bytes->items[i];
    int valid=0;
    size_t take=0;
    if(c>=0x01&&c<0x80){out[o++]=(char)c;valid=1;take=1;}
    else if(c>=0xC2&&c<0xE0&&i+1<bytes->len){
      uint32_t c1=(uint8_t)bytes->items[i+1];
      if(c1>=0x80&&c1<0xC0){out[o++]=(char)c;out[o++]=(char)c1;valid=1;take=2;}
    }else if(c>=0xE0&&c<0xF0&&i+2<bytes->len){
      uint32_t c1=(uint8_t)bytes->items[i+1],c2=(uint8_t)bytes->items[i+2];
      if(c1>=0x80&&c1<0xC0&&c2>=0x80&&c2<0xC0&&!(c==0xE0&&c1<0xA0)&&!(c==0xED&&c1>0x9F)){out[o++]=(char)c;out[o++]=(char)c1;out[o++]=(char)c2;valid=1;take=3;}
    }else if(c>=0xF0&&c<0xF5&&i+3<bytes->len){
      uint32_t c1=(uint8_t)bytes->items[i+1],c2=(uint8_t)bytes->items[i+2],c3=(uint8_t)bytes->items[i+3];
      if(c1>=0x80&&c1<0xC0&&c2>=0x80&&c2<0xC0&&c3>=0x80&&c3<0xC0&&!(c==0xF0&&c1<0x90)&&!(c==0xF4&&c1>0x8F)){out[o++]=(char)c;out[o++]=(char)c1;out[o++]=(char)c2;out[o++]=(char)c3;valid=1;take=4;}
    }
    if(valid){i+=take;}
    else{out[o++]=(char)0xEF;out[o++]=(char)0xBF;out[o++]=(char)0xBD;i++;}
  }
  out[o]='\0';
  return swpl_string_store_owned_len(out,o);
}
static int64_t swpl_store_cstr(const char *s);
/* ---- Python-basics batch: chr/ord/round, conversions, list helpers, exit ---- */
int64_t swpl_chr_id(int64_t codepoint){
  if(codepoint<0||codepoint>0x10FFFF||(codepoint>=0xD800&&codepoint<=0xDFFF)){swpl_exception_raise_named("ValueError","chr() arg not in range(0x110000)");return -1;}
  char buf[5];size_t n=0;uint32_t cp=(uint32_t)codepoint;
  if(cp<0x80){buf[n++]=(char)cp;}
  else if(cp<0x800){buf[n++]=(char)(0xC0|(cp>>6));buf[n++]=(char)(0x80|(cp&0x3F));}
  else if(cp<0x10000){buf[n++]=(char)(0xE0|(cp>>12));buf[n++]=(char)(0x80|((cp>>6)&0x3F));buf[n++]=(char)(0x80|(cp&0x3F));}
  else{buf[n++]=(char)(0xF0|(cp>>18));buf[n++]=(char)(0x80|((cp>>12)&0x3F));buf[n++]=(char)(0x80|((cp>>6)&0x3F));buf[n++]=(char)(0x80|(cp&0x3F));}
  buf[n]='\0';
  char *copy=(char*)malloc(n+1);if(!copy){swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}
  memcpy(copy,buf,n+1);return swpl_string_store_owned(copy);
}
int64_t swpl_ord_id(int64_t text_id){
  const unsigned char *text=(const unsigned char*)swpl_string_lookup(text_id);
  if(!text){swpl_exception_raise_named("ValueError","ord() expects a valid string");return 0;}
  if(!*text){swpl_exception_raise_named("TypeError","ord() expected a character, but string of length 0 found");return 0;}
  { /* Python ord() requires exactly one character. */
    size_t total=0,pos=0;const unsigned char *s=text;
    while(s[pos]){size_t w=swpl_utf8_codepoint_width(s+pos);if(!w)break;pos+=w;total++;}
    if(total!=1){char msg[96];snprintf(msg,sizeof(msg),"ord() expected a character, but string of length %zu found",total);swpl_exception_raise_named("TypeError",msg);return 0;}
  }
  size_t width=swpl_utf8_codepoint_width(text);
  if(!width){swpl_exception_raise_named("UnicodeError","string contains invalid UTF-8");return 0;}
  int64_t cp;
  if(width==1)cp=text[0];
  else if(width==2)cp=((text[0]&0x1F)<<6)|(text[1]&0x3F);
  else if(width==3)cp=((text[0]&0x0F)<<12)|((text[1]&0x3F)<<6)|(text[2]&0x3F);
  else cp=((text[0]&0x07)<<18)|((text[1]&0x3F)<<12)|((text[2]&0x3F)<<6)|(text[3]&0x3F);
  return cp;
}
double swpl_round_f64(double value){return nearbyint(value);}
int64_t swpl_bool_to_str_id(int64_t value){return swpl_store_cstr(value?"True":"False");}
int64_t swpl_i64_identity(int64_t value){return value;}
int64_t swpl_str_id_identity(int64_t value){if(!swpl_string_lookup(value)){swpl_exception_raise_named("ValueError","invalid string identifier");return -1;}return value;}
int64_t swpl_int_to_float_bits(int64_t value){double d=(double)value;int64_t bits;memcpy(&bits,&d,sizeof(bits));return bits;}
int64_t swpl_float_to_int_i64(double value){
  if(isnan(value)){swpl_exception_raise_named("ValueError","cannot convert float NaN to integer");return 0;}
  if(isinf(value)){swpl_exception_raise_named("OverflowError","cannot convert float infinity to integer");return 0;}
  return (int64_t)value;
}
int64_t swpl_nonzero_i64(int64_t value){return value!=0;}
int64_t swpl_float_truth_f64(double value){return value!=0.0;}
int64_t swpl_str_truth_id(int64_t text_id){const char *s=swpl_string_lookup(text_id);if(!s){swpl_exception_raise_named("ValueError","invalid string identifier in truthiness check");return 0;}return *s!='\0';}
int64_t swpl_list_truth(void *list){SwplNativeList *l=(SwplNativeList*)list;return l&&l->len!=0;}
int64_t swpl_map_truth(void *map){SwplNativeMap *m=(SwplNativeMap*)map;return m&&m->len!=0;}
/* Python object stringification: str(o) dispatches __str__ (falling back
 * to __repr__), repr(o) dispatches __repr__ only; both fall back to the
 * default "<Class object at 0x...>" text. The method runs under the
 * exception trampoline so a raise inside __str__/__repr__ unwinds to this
 * frame (exception stays pending) instead of bypassing the depth guard. */
static SWPL_THREAD_LOCAL int swpl_str_dispatch_depth;
static SwplMethod swpl_find_object_method(SwplObject *o,const char *name){
  if(!o)return NULL;
  for(const SwplClass *k=o->klass;k;k=k->base){
    const SwplVTable *v=k->vtable;if(!v)continue;
    for(size_t i=0;i<v->method_count;i++)if(v->method_names[i]&&strcmp(v->method_names[i],name)==0)return v->methods[i];
  }
  return NULL;
}
static int64_t swpl_object_default_repr(SwplObject *o){
  const char *name=o&&o->klass&&o->klass->name?o->klass->name:"object";
  char buf[160];
  snprintf(buf,sizeof(buf),"<%s object at 0x%" PRIx64 ">",name,(uint64_t)(uintptr_t)(void*)o);
  return swpl_store_cstr(buf);
}
typedef struct SwplStrDispatchCtx { SwplMethod method; SwplObject *object; } SwplStrDispatchCtx;
static int64_t swpl_str_dispatch_thunk(void *context){
  SwplStrDispatchCtx *ctx=(SwplStrDispatchCtx*)context;
  return ctx->method(ctx->object,NULL,0);
}
static int64_t swpl_object_dispatch_text(SwplObject *o,int prefer_str){
  if(!o)return swpl_object_default_repr(NULL);
  SwplMethod method=swpl_find_object_method(o,prefer_str?"__str__":"__repr__");
  if(!method&&prefer_str)method=swpl_find_object_method(o,"__repr__");
  if(!method)return swpl_object_default_repr(o);
  if(swpl_str_dispatch_depth>100){
    swpl_exception_raise_named("RecursionError","maximum recursion depth exceeded while stringifying an object");
    return -1;
  }
  SwplStrDispatchCtx ctx;ctx.method=method;ctx.object=o;
  int64_t result=0;
  swpl_str_dispatch_depth++;
  int jumped=swpl_exception_invoke(swpl_str_dispatch_thunk,&ctx,&result);
  swpl_str_dispatch_depth--;
  if(jumped)return -1;
  if(result<0||!swpl_string_lookup(result)){
    swpl_exception_raise_named("TypeError",prefer_str?"__str__ returned a non-string value":"__repr__ returned a non-string value");
    return -1;
  }
  return result;
}
static int64_t swpl_any_py_str_inner(int64_t value,int depth);
/* Elements of a raw (unboxed) list/map that reach the any printers were
 * never boxed (e.g. enumerate()/zip() pass-through pairs over typed
 * lists): a raw 0 there is the int 0, not None — genuine None elements
 * are boxed with the NONE tag and dispatch by tag. Unboxed scalars
 * render as ints; boxed values and heap pointers recurse normally. */
static int swpl_is_raw_scalar(int64_t value){
  const void *p=(const void*)(uintptr_t)(uint64_t)value;
  return !swpl_find_any_value(p)&&!swpl_find_native_list(p)&&!swpl_find_native_map(p)&&!swpl_find_heap_object(p);
}
static int64_t swpl_repr_any_inner(int64_t value,int64_t ascii_flag,int depth);
static int64_t swpl_raw_elem_py_str(int64_t value,int depth){
  if(swpl_is_raw_scalar(value)){char buf[32];snprintf(buf,sizeof(buf),"%" PRId64,value);return swpl_store_cstr(buf);}
  return swpl_any_py_str_inner(value,depth);
}
static int64_t swpl_raw_elem_repr(int64_t value,int64_t ascii_flag,int depth){
  if(swpl_is_raw_scalar(value)){char buf[32];snprintf(buf,sizeof(buf),"%" PRId64,value);return swpl_store_cstr(buf);}
  return swpl_repr_any_inner(value,ascii_flag,depth);
}
static int64_t swpl_any_py_str_inner(int64_t value,int depth){
  SwplAnyValue *v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  if(!v){
    SwplNativeList *rl=swpl_find_native_list((const void*)(uintptr_t)(uint64_t)value);
    if(rl&&depth<=100){
      SwplStrBuf b={0};if(!swpl_sb_putc(&b,rl->is_tuple?'(':'[')){free(b.buf);return -1;}
      for(size_t i=0;i<rl->len;i++){
        if(i&&!swpl_sb_puts(&b,", ")){free(b.buf);return -1;}
        int64_t part=swpl_raw_elem_py_str(rl->items[i],depth+1);if(part<0){free(b.buf);return -1;}
        const char *ps=swpl_string_lookup(part);if(!ps||!swpl_sb_puts(&b,ps)){free(b.buf);return -1;}
      }
      if(rl->is_tuple&&rl->len==1&&!swpl_sb_putc(&b,',')){free(b.buf);return -1;}
      if(!swpl_sb_putc(&b,rl->is_tuple?')':']')){free(b.buf);return -1;}
      return swpl_sb_store(&b);
    }
    SwplNativeMap *rm=swpl_find_native_map((const void*)(uintptr_t)(uint64_t)value);
    if(rm&&depth<=100){
      SwplStrBuf b={0};if(!swpl_sb_putc(&b,'{')){free(b.buf);return -1;}
      size_t seen=0;
      for(size_t i=0;i<rm->cap;i++){
        if(!rm->entries[i].used)continue;
        if(seen++&&!swpl_sb_puts(&b,", ")){free(b.buf);return -1;}
        int64_t kid;
        if(rm->key_kind==2){char kb[64];const char *k=swpl_string_lookup(rm->entries[i].key);snprintf(kb,sizeof(kb),"'%s'",k?k:"");kid=swpl_store_cstr(kb);}
        else{char kb[32];snprintf(kb,sizeof(kb),"%" PRId64,rm->entries[i].key);kid=swpl_store_cstr(kb);}
        if(kid<0){free(b.buf);return -1;}
        const char *ks=swpl_string_lookup(kid);if(!ks||!swpl_sb_puts(&b,ks)||!swpl_sb_puts(&b,": ")){free(b.buf);return -1;}
        int64_t part=swpl_raw_elem_py_str(rm->entries[i].value,depth+1);if(part<0){free(b.buf);return -1;}
        const char *ps=swpl_string_lookup(part);if(!ps||!swpl_sb_puts(&b,ps)){free(b.buf);return -1;}
      }
      if(!swpl_sb_putc(&b,'}')){free(b.buf);return -1;}
      return swpl_sb_store(&b);
    }
    /* Raw (unboxed) heap-object pointers reaching the any path dispatch
     * __str__/__repr__ exactly like boxed SWPL_ANY_OBJECT values. */
    {SwplObject *ho=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)value);if(ho)return swpl_object_dispatch_text(ho,1);}
    /* Unboxed 0 reaching the any path is SWPL's None literal. */
    if(value==0)return swpl_store_cstr("None");
    char buf[32];snprintf(buf,sizeof(buf),"%" PRId64,value);return swpl_store_cstr(buf);
  }
  switch(v->tag){
    case SWPL_ANY_INT:{char buf[32];snprintf(buf,sizeof(buf),"%" PRId64,v->payload);return swpl_store_cstr(buf);}
    case SWPL_ANY_FLOAT:{double d;memcpy(&d,&v->payload,sizeof(d));return swpl_float_to_str_id(d);}
    case SWPL_ANY_BOOL:return swpl_bool_to_str_id(v->payload);
    case SWPL_ANY_STR:return v->payload;
    case SWPL_ANY_NONE:return swpl_store_cstr("None");
    case SWPL_ANY_OBJECT:{
      SwplObject *o=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)v->payload);
      return swpl_object_dispatch_text(o,1);
    }
    case SWPL_ANY_FUNCTION:{char buf[64];snprintf(buf,sizeof(buf),"<function at 0x%" PRIx64 ">",(uint64_t)(uintptr_t)(void*)v);return swpl_store_cstr(buf);}
    case SWPL_ANY_LIST:{
      if(depth>100){swpl_exception_raise_named("ValueError","value is nested too deeply to stringify");return -1;}
      SwplNativeList *l=swpl_find_native_list((const void*)(uintptr_t)(uint64_t)v->payload);
      if(!l)return swpl_store_cstr("[]");
      /* Growable buffer for the repr. */
      size_t cap=64, len=0;char *buf=(char*)malloc(cap);if(!buf){swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}
      buf[0]='\0';
      /* helper macro via goto-free inline code */
      {
        const char *open=l&&l->is_tuple?"(":"[";size_t olen=1;
        if(len+olen+1>cap){cap=(len+olen+1)*2;char *nb=(char*)realloc(buf,cap);if(!nb){free(buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}buf=nb;}
        memcpy(buf+len,open,olen);len+=olen;buf[len]='\0';
      }
      for(size_t i=0;i<l->len;i++){
        if(i){const char *sep=", ";size_t sl=2;if(len+sl+1>cap){cap=(len+sl+1)*2;char *nb=(char*)realloc(buf,cap);if(!nb){free(buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}buf=nb;}memcpy(buf+len,sep,sl);len+=sl;buf[len]='\0';}
        int64_t part=swpl_raw_elem_py_str(l->items[i],depth+1);
        if(part<0){free(buf);return -1;}
        const char *ps=swpl_string_lookup(part);size_t pl=strlen(ps);
        if(len+pl+1>cap){size_t nc=cap;while(nc<len+pl+1)nc*=2;char *nb=(char*)realloc(buf,nc);if(!nb){free(buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}buf=nb;cap=nc;}
        memcpy(buf+len,ps,pl);len+=pl;buf[len]='\0';
      }
      if(l&&l->is_tuple&&l->len==1){const char *comma=",";if(len+2>cap){char *nb=(char*)realloc(buf,cap*2);if(!nb){free(buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}buf=nb;cap*=2;}memcpy(buf+len,comma,1);len+=1;buf[len]='\0';}
      {const char *close=l&&l->is_tuple?")":"]";if(len+2>cap){char *nb=(char*)realloc(buf,cap*2);if(!nb){free(buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}buf=nb;}memcpy(buf+len,close,2);len+=1;}
      return swpl_string_store_owned(buf);
    }
    case SWPL_ANY_MAP:{
      if(depth>100){swpl_exception_raise_named("ValueError","value is nested too deeply to stringify");return -1;}
      SwplNativeMap *m=swpl_find_native_map((const void*)(uintptr_t)(uint64_t)v->payload);
      if(!m)return swpl_store_cstr("{}");
      size_t cap=64,len=0;char *buf=(char*)malloc(cap);if(!buf){swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}buf[0]='{';buf[1]='\0';len=1;
      size_t seen=0;
      for(size_t i=0;i<m->cap;i++){
        if(!m->entries[i].used)continue;
        if(seen){
          const char *sep=", ";if(len+3>cap){cap*=2;char *nb=(char*)realloc(buf,cap);if(!nb){free(buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}buf=nb;}memcpy(buf+len,sep,2);len+=2;buf[len]='\0';
        }
        seen++;
        if(m->key_kind==2){const char *k=swpl_string_lookup(m->entries[i].key);
          /* quoted key */
          size_t kl=k?strlen(k):0;
          while(len+kl+4>cap){cap*=2;char *nb=(char*)realloc(buf,cap);if(!nb){free(buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}buf=nb;}
          buf[len++]='\'';if(k){memcpy(buf+len,k,kl);len+=kl;}buf[len++]='\'';buf[len]='\0';
        } else {
          char kb[32];snprintf(kb,sizeof(kb),"%" PRId64,m->entries[i].key);size_t kl=strlen(kb);
          while(len+kl+2>cap){cap*=2;char *nb=(char*)realloc(buf,cap);if(!nb){free(buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}buf=nb;}
          memcpy(buf+len,kb,kl);len+=kl;buf[len]='\0';
        }
        if(len+3>cap){cap*=2;char *nb=(char*)realloc(buf,cap);if(!nb){free(buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}buf=nb;}
        memcpy(buf+len,": ",2);len+=2;buf[len]='\0';
        int64_t part=swpl_raw_elem_py_str(m->entries[i].value,depth+1);
        if(part<0){free(buf);return -1;}
        const char *ps=swpl_string_lookup(part);size_t pl=strlen(ps);
        while(len+pl+1>cap){cap*=2;char *nb=(char*)realloc(buf,cap);if(!nb){free(buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}buf=nb;}
        memcpy(buf+len,ps,pl);len+=pl;buf[len]='\0';
      }
      if(len+2>cap){char *nb=(char*)realloc(buf,cap*2+2);if(!nb){free(buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}buf=nb;}
      buf[len]='}';buf[len+1]='\0';
      return swpl_string_store_owned(buf);
    }
    default:{
      SwplObject *o=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)v->payload);
      return swpl_object_dispatch_text(o,1);
    }
  }
}
int64_t swpl_any_to_py_str_id(int64_t value){return swpl_any_py_str_inner(value,0);}
int64_t swpl_any_to_int_id(int64_t value){
  SwplAnyValue *v=swpl_require_any(value);if(!v)return 0;
  if(v->tag==SWPL_ANY_INT||v->tag==SWPL_ANY_BOOL)return v->payload;
  if(v->tag==SWPL_ANY_FLOAT){double d;memcpy(&d,&v->payload,sizeof(d));return swpl_float_to_int_i64(d);}
  if(v->tag==SWPL_ANY_STR)return swpl_str_to_int_id(v->payload);
  swpl_exception_raise_named("TypeError","int() argument must be a string or a number, not a container");return 0;
}
int64_t swpl_any_to_float_bits(int64_t value){
  SwplAnyValue *v=swpl_require_any(value);if(!v)return 0;
  double d;
  if(v->tag==SWPL_ANY_INT||v->tag==SWPL_ANY_BOOL)d=(double)v->payload;
  else if(v->tag==SWPL_ANY_FLOAT)memcpy(&d,&v->payload,sizeof(d));
  else if(v->tag==SWPL_ANY_STR)d=swpl_str_to_float(v->payload);
  else{swpl_exception_raise_named("TypeError","float() argument must be a string or a number, not a container");return 0;}
  int64_t bits;memcpy(&bits,&d,sizeof(bits));return bits;
}
static double swpl_bits_to_f64(int64_t bits){double d;memcpy(&d,&bits,sizeof(d));return d;}
static int64_t swpl_f64_to_bits(double d){int64_t bits;memcpy(&bits,&d,sizeof(bits));return bits;}
static int swpl_cmp_i64(const void *a,const void *b){int64_t x=*(const int64_t*)a,y=*(const int64_t*)b;return (x>y)-(x<y);}
static int swpl_cmp_f64bits(const void *a,const void *b){double x=swpl_bits_to_f64(*(const int64_t*)a),y=swpl_bits_to_f64(*(const int64_t*)b);if(isnan(x))return isnan(y)?0:1;if(isnan(y))return -1;return (x>y)-(x<y);}
static int swpl_cmp_strid(const void *a,const void *b){const char *x=swpl_string_lookup(*(const int64_t*)a),*y=swpl_string_lookup(*(const int64_t*)b);if(!x||!y)return 0;return strcmp(x,y);}
static int swpl_any_compare(int64_t a,int64_t b);
static int swpl_any_compare(int64_t a,int64_t b){
  SwplAnyValue *va=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)a);
  SwplAnyValue *vb=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)b);
  if(!va||!vb){return (a>b)-(a<b);}
  int na=(va->tag==SWPL_ANY_INT||va->tag==SWPL_ANY_BOOL||va->tag==SWPL_ANY_FLOAT);
  int nb=(vb->tag==SWPL_ANY_INT||vb->tag==SWPL_ANY_BOOL||vb->tag==SWPL_ANY_FLOAT);
  if(na&&nb){
    if(va->tag==SWPL_ANY_FLOAT||vb->tag==SWPL_ANY_FLOAT){
      double x=va->tag==SWPL_ANY_FLOAT?swpl_bits_to_f64(va->payload):(double)va->payload;
      double y=vb->tag==SWPL_ANY_FLOAT?swpl_bits_to_f64(vb->payload):(double)vb->payload;
      if(isnan(x))return isnan(y)?0:1;
      if(isnan(y))return -1;
      return (x>y)-(x<y);
    }
    return (va->payload>vb->payload)-(va->payload<vb->payload);
  }
  if(va->tag==SWPL_ANY_STR&&vb->tag==SWPL_ANY_STR){
    const char *x=swpl_string_lookup(va->payload),*y=swpl_string_lookup(vb->payload);
    if(!x||!y)return 0;
    return strcmp(x,y);
  }
  swpl_exception_raise_named("TypeError","values are not comparable for sorting/min/max");
  return 0;
}
static int swpl_cmp_any(const void *a,const void *b){return swpl_any_compare(*(const int64_t*)a,*(const int64_t*)b);}
static SwplNativeList *swpl_list_arg(void *list,const char *name){
  if(!list){swpl_exception_raise_named("TypeError",name);return NULL;}
  SwplAnyValue *v=swpl_find_any_value(list);
  if(v){
    if(v->tag!=SWPL_ANY_LIST){swpl_exception_raise_named("TypeError",name);return NULL;}
    SwplNativeList *inner=swpl_find_native_list((const void*)(uintptr_t)(uint64_t)v->payload);
    if(!inner)swpl_exception_raise_named("TypeError",name);
    return inner;
  }
  SwplNativeList *l=swpl_find_native_list(list);
  if(!l)swpl_exception_raise_named("TypeError",name);
  return l;
}
static void *swpl_list_sorted_mode(void *list,int mode){
  SwplNativeList *l=swpl_list_arg(list,"sorted() expects a list");
  if(!l)return NULL;
  void *out=swpl_list_new();if(!out)return NULL;
  if(l->len==0)return out;
  int64_t *copy=(int64_t*)malloc(l->len*sizeof(int64_t));
  if(!copy){swpl_exception_raise_named("MemoryError","unable to allocate sorted copy");return out;}
  memcpy(copy,l->items,l->len*sizeof(int64_t));
  if(mode==0)qsort(copy,l->len,sizeof(int64_t),swpl_cmp_i64);
  else if(mode==1)qsort(copy,l->len,sizeof(int64_t),swpl_cmp_f64bits);
  else if(mode==2)qsort(copy,l->len,sizeof(int64_t),swpl_cmp_strid);
  else qsort(copy,l->len,sizeof(int64_t),swpl_cmp_any);
  for(size_t i=0;i<l->len;i++){swpl_list_push(out,copy[i]);if(swpl_exception_pending())break;}
  free(copy);
  return out;
}
void *swpl_list_sorted_int(void *list){return swpl_list_sorted_mode(list,0);}
void *swpl_list_sorted_f64(void *list){return swpl_list_sorted_mode(list,1);}
void *swpl_list_sorted_str(void *list){return swpl_list_sorted_mode(list,2);}
void *swpl_list_sorted_any(void *list){return swpl_list_sorted_mode(list,3);}
void *swpl_list_reversed(void *list){
  SwplNativeList *l=swpl_list_arg(list,"reversed() expects a list");
  if(!l)return NULL;
  void *out=swpl_list_new();if(!out)return NULL;
  for(size_t i=l->len;i>0;i--){swpl_list_push(out,l->items[i-1]);if(swpl_exception_pending())break;}
  return out;
}
int64_t swpl_str_reversed_id(int64_t text_id){
  const unsigned char *text=(const unsigned char*)swpl_string_lookup(text_id);
  if(!text){swpl_exception_raise_named("ValueError","reversed() expects a valid string");return -1;}
  size_t bytes=strlen((const char*)text);
  size_t *offs=(size_t*)malloc((bytes+1)*sizeof(size_t));
  if(!offs){swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}
  size_t count=0,pos=0;
  while(pos<bytes){size_t w=swpl_utf8_codepoint_width(text+pos);if(!w){free(offs);swpl_exception_raise_named("UnicodeError","string contains invalid UTF-8");return -1;}offs[count++]=pos;pos+=w;}
  char *copy=(char*)malloc(bytes+1);if(!copy){free(offs);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}
  size_t out=0;
  for(size_t i=count;i>0;i--){size_t start=offs[i-1];size_t w=(i<count?offs[i]:bytes)-start;memcpy(copy+out,text+start,w);out+=w;}
  copy[out]='\0';free(offs);
  return swpl_string_store_owned(copy);
}
int64_t swpl_list_sum_int(void *list){
  SwplNativeList *l=swpl_list_arg(list,"sum() expects a list");
  if(!l)return 0;
  int64_t total=0;
  for(size_t i=0;i<l->len;i++){int64_t next;if(__builtin_add_overflow(total,l->items[i],&next)){swpl_exception_raise_named("OverflowError","sum() integer overflow");return 0;}total=next;}
  return total;
}
double swpl_list_sum_f64(void *list){
  SwplNativeList *l=swpl_list_arg(list,"sum() expects a list");
  if(!l)return 0.0;
  double total=0.0;
  for(size_t i=0;i<l->len;i++)total+=swpl_bits_to_f64(l->items[i]);
  return total;
}
int64_t swpl_list_sum_any(void *list){
  SwplNativeList *l=swpl_list_arg(list,"sum() expects a list");
  if(!l)return 0;
  int64_t itotal=0;double ftotal=0.0;int floating=0;
  for(size_t i=0;i<l->len;i++){
    SwplAnyValue *v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)l->items[i]);
    if(!v){
      int64_t raw=l->items[i];
      if(floating){ftotal+=(double)raw;}
      else{int64_t next;if(__builtin_add_overflow(itotal,raw,&next)){swpl_exception_raise_named("OverflowError","sum() integer overflow");return 0;}itotal=next;}
      continue;
    }
    if(v->tag==SWPL_ANY_FLOAT){if(!floating){ftotal=(double)itotal;floating=1;}ftotal+=swpl_bits_to_f64(v->payload);}
    else if(v->tag==SWPL_ANY_INT||v->tag==SWPL_ANY_BOOL){
      if(floating)ftotal+=(double)v->payload;
      else{int64_t next;if(__builtin_add_overflow(itotal,v->payload,&next)){swpl_exception_raise_named("OverflowError","sum() integer overflow");return 0;}itotal=next;}
    } else {swpl_exception_raise_named("TypeError","sum() elements must be numbers");return 0;}
  }
  if(floating)return swpl_any_box(SWPL_ANY_FLOAT,swpl_f64_to_bits(ftotal));
  return swpl_any_box(SWPL_ANY_INT,itotal);
}
int64_t swpl_list_min_int(void *list){
  SwplNativeList *l=swpl_list_arg(list,"min() expects a list");if(!l)return 0;
  if(!l->len){swpl_exception_raise_named("ValueError","min() arg is an empty sequence");return 0;}
  int64_t best=l->items[0];for(size_t i=1;i<l->len;i++)if(l->items[i]<best)best=l->items[i];return best;
}
int64_t swpl_list_max_int(void *list){
  SwplNativeList *l=swpl_list_arg(list,"max() expects a list");if(!l)return 0;
  if(!l->len){swpl_exception_raise_named("ValueError","max() arg is an empty sequence");return 0;}
  int64_t best=l->items[0];for(size_t i=1;i<l->len;i++)if(l->items[i]>best)best=l->items[i];return best;
}
double swpl_list_min_f64(void *list){
  SwplNativeList *l=swpl_list_arg(list,"min() expects a list");if(!l)return 0.0;
  if(!l->len){swpl_exception_raise_named("ValueError","min() arg is an empty sequence");return 0.0;}
  double best=swpl_bits_to_f64(l->items[0]);
  for(size_t i=1;i<l->len;i++){double v=swpl_bits_to_f64(l->items[i]);if(!isnan(v)&&(isnan(best)||v<best))best=v;}
  return best;
}
double swpl_list_max_f64(void *list){
  SwplNativeList *l=swpl_list_arg(list,"max() expects a list");if(!l)return 0.0;
  if(!l->len){swpl_exception_raise_named("ValueError","max() arg is an empty sequence");return 0.0;}
  double best=swpl_bits_to_f64(l->items[0]);
  for(size_t i=1;i<l->len;i++){double v=swpl_bits_to_f64(l->items[i]);if(isnan(best)?!isnan(v):(v>best))best=v;}
  return best;
}
int64_t swpl_list_min_str(void *list){
  SwplNativeList *l=swpl_list_arg(list,"min() expects a list");if(!l)return 0;
  if(!l->len){swpl_exception_raise_named("ValueError","min() arg is an empty sequence");return 0;}
  int64_t best=l->items[0];const char *bs=swpl_string_lookup(best);
  for(size_t i=1;i<l->len;i++){const char *s=swpl_string_lookup(l->items[i]);if(bs&&s&&strcmp(s,bs)<0){best=l->items[i];bs=s;}}
  return best;
}
int64_t swpl_list_max_str(void *list){
  SwplNativeList *l=swpl_list_arg(list,"max() expects a list");if(!l)return 0;
  if(!l->len){swpl_exception_raise_named("ValueError","max() arg is an empty sequence");return 0;}
  int64_t best=l->items[0];const char *bs=swpl_string_lookup(best);
  for(size_t i=1;i<l->len;i++){const char *s=swpl_string_lookup(l->items[i]);if(bs&&s&&strcmp(s,bs)>0){best=l->items[i];bs=s;}}
  return best;
}
int64_t swpl_list_min_any(void *list){
  SwplNativeList *l=swpl_list_arg(list,"min() expects a list");if(!l)return 0;
  if(!l->len){swpl_exception_raise_named("ValueError","min() arg is an empty sequence");return 0;}
  int64_t best=l->items[0];for(size_t i=1;i<l->len;i++){if(swpl_any_compare(l->items[i],best)<0)best=l->items[i];if(swpl_exception_pending())return 0;}return best;
}
int64_t swpl_list_max_any(void *list){
  SwplNativeList *l=swpl_list_arg(list,"max() expects a list");if(!l)return 0;
  if(!l->len){swpl_exception_raise_named("ValueError","max() arg is an empty sequence");return 0;}
  int64_t best=l->items[0];for(size_t i=1;i<l->len;i++){if(swpl_any_compare(l->items[i],best)>0)best=l->items[i];if(swpl_exception_pending())return 0;}return best;
}
void *swpl_str_to_char_list(int64_t text_id){
  const unsigned char *text=(const unsigned char*)swpl_string_lookup(text_id);
  void *list=swpl_list_new();if(!list)return NULL;
  if(!text){swpl_exception_raise_named("ValueError","list() expects a valid string");return list;}
  size_t bytes=strlen((const char*)text),pos=0;
  while(pos<bytes){size_t w=swpl_utf8_codepoint_width(text+pos);if(!w){swpl_exception_raise_named("UnicodeError","string contains invalid UTF-8");return list;}char *copy=(char*)malloc(w+1);if(!copy){swpl_exception_raise_named("MemoryError","unable to allocate string");return list;}memcpy(copy,text+pos,w);copy[w]='\0';int64_t id=swpl_string_store_owned(copy);swpl_list_push(list,id);if(swpl_exception_pending())return list;pos+=w;}
  return list;
}
int64_t swpl_sys_exit(int64_t code){fflush(stdout);exit((int)code);return code;}
/* ---- Python-builtins batch 2: hex/oct/bin, hash, repr/ascii, pow, divmod, all/any, bytes, enumerate/zip, callable, id, gc, format ---- */
static int64_t swpl_radix_id(int64_t value,int base){
  char buf[80];uint64_t mag=value<0?(uint64_t)(-(value+1))+1:(uint64_t)value;
  const char *digits="0123456789abcdef";char tmp[65];int n=0;
  if(!mag)tmp[n++]='0';
  while(mag){tmp[n++]=digits[mag%(uint64_t)base];
  mag/=(uint64_t)base;
  }
  const char *prefix=base==16?"0x":base==8?"0o":"0b";size_t plen=2;size_t pos=0;
  if(value<0)buf[pos++]='-';
  memcpy(buf+pos,prefix,plen);
  pos+=plen;
  while(n)buf[pos++]=tmp[--n];
  buf[pos]='\0';
  return swpl_store_cstr(buf);
}
int64_t swpl_int_hex_id(int64_t v){return swpl_radix_id(v,16);}
int64_t swpl_int_hex_upper_id(int64_t v){int64_t id=swpl_radix_id(v,16);const char*s=swpl_string_lookup(id);if(s){char*b=NULL;size_t n=strlen(s);b=(char*)malloc(n+1);if(b){memcpy(b,s,n+1);for(size_t i=0;i<n;i++)if(b[i]>='a'&&b[i]<='f')b[i]-=32;return swpl_string_store_owned(b);}}return id;}
int64_t swpl_int_oct_id(int64_t v){return swpl_radix_id(v,8);}
int64_t swpl_int_bin_id(int64_t v){return swpl_radix_id(v,2);}
int64_t swpl_f64_bits(double d){int64_t b;memcpy(&b,&d,sizeof(b));return b;}
static uint64_t swpl_mix64(uint64_t x){x^=x>>33;x*=UINT64_C(0xff51afd7ed558ccd);x^=x>>33;x*=UINT64_C(0xc4ceb9fe1a85ec53);x^=x>>33;return x;}
int64_t swpl_hash_i64(int64_t v){return v==-1?-2:v;}
int64_t swpl_hash_str_id(int64_t id){
  const unsigned char *s=(const unsigned char*)swpl_string_lookup(id);
  if(!s){swpl_exception_raise_named("ValueError","hash() expects a valid string");return 0;}
  uint64_t h=swpl_string_hash_of_len((const char*)s,swpl_cached_bytelen(id,(const char*)s));
  return (int64_t)swpl_mix64(h);
}
int64_t swpl_hash_f64_bits(int64_t bits){
  double d;memcpy(&d,&bits,sizeof(d));
  if(isnan(d))return 0;
  if(d==floor(d)&&d>=-9.0e18&&d<=9.0e18)return swpl_hash_i64((int64_t)d);
  return (int64_t)swpl_mix64((uint64_t)bits);
}
static int64_t swpl_hash_any_inner(int64_t value){
  SwplAnyValue *v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  if(!v)return swpl_hash_i64(value);
  switch(v->tag){
    case SWPL_ANY_INT:case SWPL_ANY_BOOL:return swpl_hash_i64(v->payload);
    case SWPL_ANY_FLOAT:return swpl_hash_f64_bits(v->payload);
    case SWPL_ANY_STR:return swpl_hash_str_id(v->payload);
    case SWPL_ANY_NONE:return 0;
    case SWPL_ANY_LIST:swpl_exception_raise_named("TypeError","unhashable type: 'list'");return 0;
    case SWPL_ANY_MAP:swpl_exception_raise_named("TypeError","unhashable type: 'dict'");return 0;
    default:return (int64_t)swpl_mix64((uint64_t)(uintptr_t)(void*)v);
  }
}
int64_t swpl_hash_any(int64_t value){return swpl_hash_any_inner(value);}
static int swpl_sb_putn2(SwplStrBuf *b,const char *s,size_t n){return swpl_sb_putn(b,s,n);}
int64_t swpl_repr_str_id(int64_t id,int64_t ascii_flag){
  const unsigned char *s=(const unsigned char*)swpl_string_lookup(id);
  if(!s){swpl_exception_raise_named("ValueError","repr() expects a valid string");return -1;}
  int has_single=strchr((const char*)s,'\'')!=NULL,has_double=strchr((const char*)s,'"')!=NULL;
  char quote=(has_single&&!has_double)?'"':'\'';
  SwplStrBuf b={0};if(!swpl_sb_putc(&b,quote))goto fail;
  for(size_t i=0;s[i];){
    unsigned char c=s[i];
    if(c=='\\'){if(!swpl_sb_puts(&b,"\\\\"))goto fail;i++;continue;}
    if(c==(unsigned char)quote){if(!swpl_sb_putc(&b,'\\')||!swpl_sb_putc(&b,(char)c))goto fail;i++;continue;}
    if(c=='\n'){if(!swpl_sb_puts(&b,"\\n"))goto fail;i++;continue;}
    if(c=='\r'){if(!swpl_sb_puts(&b,"\\r"))goto fail;i++;continue;}
    if(c=='\t'){if(!swpl_sb_puts(&b,"\\t"))goto fail;i++;continue;}
    if(c<0x20||c==0x7f){char tmp[8];snprintf(tmp,sizeof(tmp),"\\x%02x",c);if(!swpl_sb_puts(&b,tmp))goto fail;i++;continue;}
    if(ascii_flag&&c>=0x80){
      size_t w=swpl_utf8_codepoint_width(s+i);uint32_t cp=0;char tmp[16];
      if(w==2)cp=((s[i]&0x1F)<<6)|(s[i+1]&0x3F);
      else if(w==3)cp=((s[i]&0x0F)<<12)|((s[i+1]&0x3F)<<6)|(s[i+2]&0x3F);
      else if(w==4)cp=((s[i]&0x07)<<18)|((s[i+1]&0x3F)<<12)|((s[i+2]&0x3F)<<6)|(s[i+3]&0x3F);
      else cp=c;
      if(cp<256)snprintf(tmp,sizeof(tmp),"\\x%02x",cp);
      else if(cp<0x10000)snprintf(tmp,sizeof(tmp),"\\u%04x",cp);
      else snprintf(tmp,sizeof(tmp),"\\U%08x",cp);
      if(!swpl_sb_puts(&b,tmp))goto fail;
      i+=w?w:1;
      continue;
    }
    if(!swpl_sb_putc(&b,(char)c))goto fail;
    i++;
  }
  if(!swpl_sb_putc(&b,quote))goto fail;
  return swpl_sb_store(&b);
fail:free(b.buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;
}
static int64_t swpl_repr_any_inner(int64_t value,int64_t ascii_flag,int depth){
  SwplAnyValue *v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  if(!v){
    /* Raw (unboxed) list/map pointers appear as elements of typed nested
       lists and of enumerate()/zip() results; render them recursively. */
    SwplNativeList *rl=swpl_find_native_list((const void*)(uintptr_t)(uint64_t)value);
    if(rl&&depth<=100){
      SwplStrBuf b={0};if(!swpl_sb_putc(&b,rl->is_tuple?'(':'[')){free(b.buf);return -1;}
      for(size_t i=0;i<rl->len;i++){
        if(i&&!swpl_sb_puts(&b,", ")){free(b.buf);return -1;}
        int64_t part=swpl_raw_elem_repr(rl->items[i],ascii_flag,depth+1);if(part<0){free(b.buf);return -1;}
        const char *ps=swpl_string_lookup(part);if(!ps||!swpl_sb_puts(&b,ps)){free(b.buf);return -1;}
      }
      if(rl->is_tuple&&rl->len==1&&!swpl_sb_putc(&b,',')){free(b.buf);return -1;}
      if(!swpl_sb_putc(&b,rl->is_tuple?')':']')){free(b.buf);return -1;}
      return swpl_sb_store(&b);
    }
    SwplNativeMap *rm=swpl_find_native_map((const void*)(uintptr_t)(uint64_t)value);
    if(rm&&depth<=100){
      SwplStrBuf b={0};if(!swpl_sb_putc(&b,'{')){free(b.buf);return -1;}
      size_t seen=0;
      for(size_t i=0;i<rm->cap;i++){
        if(!rm->entries[i].used)continue;
        if(seen++&&!swpl_sb_puts(&b,", ")){free(b.buf);return -1;}
        int64_t kid;
        if(rm->key_kind==2)kid=swpl_repr_str_id(rm->entries[i].key,ascii_flag);
        else{char kb[32];snprintf(kb,sizeof(kb),"%" PRId64,rm->entries[i].key);kid=swpl_store_cstr(kb);}
        if(kid<0){free(b.buf);return -1;}
        const char *ks=swpl_string_lookup(kid);if(!ks||!swpl_sb_puts(&b,ks)||!swpl_sb_puts(&b,": ")){free(b.buf);return -1;}
        int64_t part=swpl_raw_elem_repr(rm->entries[i].value,ascii_flag,depth+1);if(part<0){free(b.buf);return -1;}
        const char *ps=swpl_string_lookup(part);if(!ps||!swpl_sb_puts(&b,ps)){free(b.buf);return -1;}
      }
      if(!swpl_sb_putc(&b,'}')){free(b.buf);return -1;}
      return swpl_sb_store(&b);
    }
    /* Raw (unboxed) heap-object pointers reaching the any path dispatch
     * __repr__ exactly like boxed SWPL_ANY_OBJECT values. */
    {SwplObject *ho=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)value);if(ho)return swpl_object_dispatch_text(ho,0);}
    /* Unboxed 0 reaching the any path is SWPL's None literal. */
    if(value==0)return swpl_store_cstr("None");
    char buf[32];snprintf(buf,sizeof(buf),"%" PRId64,value);return swpl_store_cstr(buf);
  }
  switch(v->tag){
    case SWPL_ANY_INT:{char buf[32];snprintf(buf,sizeof(buf),"%" PRId64,v->payload);return swpl_store_cstr(buf);}
    case SWPL_ANY_FLOAT:{double d;memcpy(&d,&v->payload,sizeof(d));return swpl_float_to_str_id(d);}
    case SWPL_ANY_BOOL:return swpl_bool_to_str_id(v->payload);
    case SWPL_ANY_STR:return swpl_repr_str_id(v->payload,ascii_flag);
    case SWPL_ANY_NONE:return swpl_store_cstr("None");
    case SWPL_ANY_OBJECT:{
      SwplObject *o=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)v->payload);
      return swpl_object_dispatch_text(o,0);
    }
    case SWPL_ANY_LIST:{
      if(depth>100){swpl_exception_raise_named("ValueError","value is nested too deeply for repr()");return -1;}
      SwplNativeList *l=swpl_find_native_list((const void*)(uintptr_t)(uint64_t)v->payload);
      SwplStrBuf b={0};if(!swpl_sb_putc(&b,l&&l->is_tuple?'(':'['))goto fail_list;
      if(l)for(size_t i=0;i<l->len;i++){
        if(i&&!swpl_sb_puts(&b,", "))goto fail_list;
        int64_t part=swpl_raw_elem_repr(l->items[i],ascii_flag,depth+1);if(part<0){free(b.buf);return -1;}
        const char *ps=swpl_string_lookup(part);if(!ps||!swpl_sb_putn2(&b,ps,strlen(ps))){free(b.buf);return -1;}
      }
      if(l&&l->is_tuple&&l->len==1&&!swpl_sb_putc(&b,','))goto fail_list;
      if(!swpl_sb_putc(&b,l&&l->is_tuple?')':']'))goto fail_list;
      return swpl_sb_store(&b);
      fail_list:free(b.buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;
    }
    case SWPL_ANY_MAP:{
      if(depth>100){swpl_exception_raise_named("ValueError","value is nested too deeply for repr()");return -1;}
      SwplNativeMap *m=swpl_find_native_map((const void*)(uintptr_t)(uint64_t)v->payload);
      SwplStrBuf b={0};if(!swpl_sb_putc(&b,'{'))goto fail_map;
      size_t seen=0;
      if(m)for(size_t i=0;i<m->cap;i++){
        if(!m->entries[i].used)continue;
        if(seen++&&!swpl_sb_puts(&b,", "))goto fail_map;
        int64_t kid=m->key_kind==2?swpl_repr_str_id(m->entries[i].key,ascii_flag):swpl_store_cstr("");
        if(m->key_kind!=2){char kb[32];snprintf(kb,sizeof(kb),"%" PRId64,m->entries[i].key);kid=swpl_store_cstr(kb);}
        if(kid<0){free(b.buf);return -1;}
        const char *ks=swpl_string_lookup(kid);if(!ks||!swpl_sb_puts(&b,ks)||!swpl_sb_puts(&b,": "))goto fail_map;
        int64_t part=swpl_raw_elem_repr(m->entries[i].value,ascii_flag,depth+1);if(part<0){free(b.buf);return -1;}
        const char *ps=swpl_string_lookup(part);if(!ps||!swpl_sb_puts(&b,ps))goto fail_map;
      }
      if(!swpl_sb_putc(&b,'}'))goto fail_map;
      return swpl_sb_store(&b);
      fail_map:free(b.buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;
    }
    case SWPL_ANY_FUNCTION:{char buf[64];snprintf(buf,sizeof(buf),"<function at 0x%" PRIx64 ">",(uint64_t)(uintptr_t)(void*)v);return swpl_store_cstr(buf);}
    default:{
      SwplObject *o=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)v->payload);
      return swpl_object_dispatch_text(o,0);
    }
  }
}
int64_t swpl_repr_any(int64_t value){return swpl_repr_any_inner(value,0,0);}
int64_t swpl_ascii_any(int64_t value){return swpl_repr_any_inner(value,1,0);}
int64_t swpl_list_repr_int(void *list){
  SwplNativeList *l=swpl_list_arg(list,"repr() expects a list");if(!l)return -1;
  SwplStrBuf b={0};if(!swpl_sb_putc(&b,l->is_tuple?'(':'['))goto fail;
  for(size_t i=0;i<l->len;i++){if(i&&!swpl_sb_puts(&b,", "))goto fail;char buf[32];snprintf(buf,sizeof(buf),"%" PRId64,l->items[i]);if(!swpl_sb_puts(&b,buf))goto fail;}
  if(l->is_tuple&&l->len==1&&!swpl_sb_putc(&b,','))goto fail;
  if(!swpl_sb_putc(&b,l->is_tuple?')':']'))goto fail;
  return swpl_sb_store(&b);
fail:free(b.buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;
}
int64_t swpl_list_repr_str(void *list){
  SwplNativeList *l=swpl_list_arg(list,"repr() expects a list");if(!l)return -1;
  SwplStrBuf b={0};if(!swpl_sb_putc(&b,l->is_tuple?'(':'['))goto fail;
  for(size_t i=0;i<l->len;i++){if(i&&!swpl_sb_puts(&b,", "))goto fail;int64_t part=swpl_repr_str_id(l->items[i],0);if(part<0){free(b.buf);return -1;}const char*ps=swpl_string_lookup(part);if(!ps||!swpl_sb_puts(&b,ps)){free(b.buf);return -1;}}
  if(l->is_tuple&&l->len==1&&!swpl_sb_putc(&b,','))goto fail;
  if(!swpl_sb_putc(&b,l->is_tuple?')':']'))goto fail;
  return swpl_sb_store(&b);
fail:free(b.buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;
}
int64_t swpl_list_repr_f64(void *list){
  SwplNativeList *l=swpl_list_arg(list,"repr() expects a list");if(!l)return -1;
  SwplStrBuf b={0};if(!swpl_sb_putc(&b,l->is_tuple?'(':'['))goto fail;
  for(size_t i=0;i<l->len;i++){if(i&&!swpl_sb_puts(&b,", "))goto fail;double d;memcpy(&d,&l->items[i],sizeof(d));int64_t part=swpl_float_to_str_id(d);if(part<0){free(b.buf);return -1;}const char*ps=swpl_string_lookup(part);if(!ps||!swpl_sb_puts(&b,ps)){free(b.buf);return -1;}}
  if(l->is_tuple&&l->len==1&&!swpl_sb_putc(&b,','))goto fail;
  if(!swpl_sb_putc(&b,l->is_tuple?')':']'))goto fail;
  return swpl_sb_store(&b);
fail:free(b.buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;
}
int64_t swpl_list_repr_bool(void *list){
  SwplNativeList *l=swpl_list_arg(list,"repr() expects a list");if(!l)return -1;
  SwplStrBuf b={0};if(!swpl_sb_putc(&b,l->is_tuple?'(':'['))goto fail;
  for(size_t i=0;i<l->len;i++){if(i&&!swpl_sb_puts(&b,", "))goto fail;if(!swpl_sb_puts(&b,l->items[i]?"True":"False"))goto fail;}
  if(l->is_tuple&&l->len==1&&!swpl_sb_putc(&b,','))goto fail;
  if(!swpl_sb_putc(&b,l->is_tuple?')':']'))goto fail;
  return swpl_sb_store(&b);
fail:free(b.buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;
}
int64_t swpl_list_repr_str_ascii(void *list){
  SwplNativeList *l=swpl_list_arg(list,"repr() expects a list");if(!l)return -1;
  SwplStrBuf b={0};if(!swpl_sb_putc(&b,l->is_tuple?'(':'['))goto fail;
  for(size_t i=0;i<l->len;i++){if(i&&!swpl_sb_puts(&b,", "))goto fail;int64_t part=swpl_repr_str_id(l->items[i],1);if(part<0){free(b.buf);return -1;}const char*ps=swpl_string_lookup(part);if(!ps||!swpl_sb_puts(&b,ps)){free(b.buf);return -1;}}
  if(l->is_tuple&&l->len==1&&!swpl_sb_putc(&b,','))goto fail;
  if(!swpl_sb_putc(&b,l->is_tuple?')':']'))goto fail;
  return swpl_sb_store(&b);
fail:free(b.buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;
}
/* Element modes: 0 int, 1 float bits, 2 str id, 3 boxed any, 4 bool. */
static int swpl_sb_put_repr_item(SwplStrBuf *b,int64_t item,int64_t mode,int64_t ascii_flag){
  char buf[32];
  switch((int)mode){
    case 1:{double d;memcpy(&d,&item,sizeof(d));int64_t part=swpl_float_to_str_id(d);if(part<0)return 0;const char*ps=swpl_string_lookup(part);return ps&&swpl_sb_puts(b,ps);}
    case 2:{int64_t part=swpl_repr_str_id(item,ascii_flag);if(part<0)return 0;const char*ps=swpl_string_lookup(part);return ps&&swpl_sb_puts(b,ps);}
    case 4:return swpl_sb_puts(b,item?"True":"False");
    case 3:{int64_t part=swpl_repr_any_inner(item,ascii_flag,0);if(part<0)return 0;const char*ps=swpl_string_lookup(part);return ps&&swpl_sb_puts(b,ps);}
    default:snprintf(buf,sizeof(buf),"%" PRId64,item);return swpl_sb_puts(b,buf);
  }
}
int64_t swpl_list_repr_nested_mode(void *outer,int64_t inner_mode,int64_t ascii_flag){
  SwplNativeList *o=swpl_list_arg(outer,"repr() expects a list");if(!o)return -1;
  SwplStrBuf b={0};if(!swpl_sb_putc(&b,o->is_tuple?'(':'['))goto fail;
  for(size_t i=0;i<o->len;i++){
    if(i&&!swpl_sb_puts(&b,", "))goto fail;
    void *ip=(void*)(uintptr_t)(uint64_t)o->items[i];
    SwplAnyValue *bv=swpl_find_any_value(ip);
    SwplNativeList *inner=(bv&&bv->tag==SWPL_ANY_LIST)?swpl_find_native_list((const void*)(uintptr_t)(uint64_t)bv->payload):swpl_find_native_list(ip);
    if(!swpl_sb_putc(&b,inner&&inner->is_tuple?'(':'['))goto fail;
    if(inner)for(size_t j=0;j<inner->len;j++){
      if(j&&!swpl_sb_puts(&b,", "))goto fail;
      if(!swpl_sb_put_repr_item(&b,inner->items[j],inner_mode,ascii_flag)){free(b.buf);return -1;}
    }
    if(inner&&inner->is_tuple&&inner->len==1&&!swpl_sb_putc(&b,','))goto fail;
    if(!swpl_sb_putc(&b,inner&&inner->is_tuple?')':']'))goto fail;
  }
  if(o->is_tuple&&o->len==1&&!swpl_sb_putc(&b,','))goto fail;
  if(!swpl_sb_putc(&b,o->is_tuple?')':']'))goto fail;
  return swpl_sb_store(&b);
fail:free(b.buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;
}
int64_t swpl_map_repr_mode(void *map,int64_t value_mode,int64_t ascii_flag){
  SwplNativeMap *m=swpl_find_native_map(map);
  if(!m){SwplAnyValue *bv=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)(int64_t)(uintptr_t)map);if(bv&&bv->tag==SWPL_ANY_MAP)m=swpl_find_native_map((const void*)(uintptr_t)(uint64_t)bv->payload);}
  if(!m){swpl_exception_raise_named("TypeError","repr() expects a map");return -1;}
  SwplStrBuf b={0};if(!swpl_sb_putc(&b,'{'))goto fail;
  size_t seen=0;
  for(size_t i=0;i<m->cap;i++){
    if(!m->entries[i].used)continue;
    if(seen++&&!swpl_sb_puts(&b,", "))goto fail;
    int64_t kid;
    if(m->key_kind==2)kid=swpl_repr_str_id(m->entries[i].key,ascii_flag);
    else{char kb[32];snprintf(kb,sizeof(kb),"%" PRId64,m->entries[i].key);kid=swpl_store_cstr(kb);}
    if(kid<0){free(b.buf);return -1;}
    const char *ks=swpl_string_lookup(kid);if(!ks||!swpl_sb_puts(&b,ks)||!swpl_sb_puts(&b,": "))goto fail;
    if(!swpl_sb_put_repr_item(&b,m->entries[i].value,value_mode,ascii_flag)){free(b.buf);return -1;}
  }
  if(!swpl_sb_putc(&b,'}'))goto fail;
  return swpl_sb_store(&b);
fail:free(b.buf);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;
}
int64_t swpl_any_type_name_id(int64_t value){
  SwplAnyValue *v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  if(!v)return swpl_store_cstr("int");
  switch(v->tag){
    case SWPL_ANY_INT:return swpl_store_cstr("int");
    case SWPL_ANY_FLOAT:return swpl_store_cstr("float");
    case SWPL_ANY_BOOL:return swpl_store_cstr("bool");
    case SWPL_ANY_STR:return swpl_store_cstr("str");
    case SWPL_ANY_NONE:return swpl_store_cstr("NoneType");
    case SWPL_ANY_LIST:return swpl_store_cstr("list");
    case SWPL_ANY_MAP:return swpl_store_cstr("dict");
    case SWPL_ANY_FUNCTION:return swpl_store_cstr("function");
    default:{
      SwplObject *o=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)v->payload);
      return swpl_store_cstr(o&&o->klass&&o->klass->name?o->klass->name:"object");
    }
  }
}
int64_t swpl_any_isinstance_name(int64_t value,int64_t name_id){
  const char *name=swpl_string_lookup(name_id);if(!name)return 0;
  SwplAnyValue *v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  if(!v)return strcmp(name,"int")==0;
  if(!strcmp(name,"object"))return 1;
  if(!strcmp(name,"int"))return v->tag==SWPL_ANY_INT||v->tag==SWPL_ANY_BOOL;
  if(!strcmp(name,"bool"))return v->tag==SWPL_ANY_BOOL;
  if(!strcmp(name,"float"))return v->tag==SWPL_ANY_FLOAT;
  if(!strcmp(name,"str")||!strcmp(name,"string"))return v->tag==SWPL_ANY_STR;
  if(!strcmp(name,"list"))return v->tag==SWPL_ANY_LIST;
  if(!strcmp(name,"dict")||!strcmp(name,"map"))return v->tag==SWPL_ANY_MAP;
  if(!strcmp(name,"None")||!strcmp(name,"NoneType"))return v->tag==SWPL_ANY_NONE;
  if(!strcmp(name,"function"))return v->tag==SWPL_ANY_FUNCTION;
  if(v->tag==SWPL_ANY_OBJECT){SwplObject*o=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)v->payload);return o?swpl_object_is_instance_of_name_id(o,name_id):0;}
  return 0;
}
int64_t swpl_object_isinstance_name(int64_t object_value,int64_t name_id){
  const char *name=swpl_string_lookup(name_id);
  SwplObject *o=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)object_value);
  if(!o)return 0;
  if(name&&!strcmp(name,"object"))return 1;
  return swpl_object_is_instance_of_name_id(o,name_id);
}
int64_t swpl_pow_int(int64_t base,int64_t exponent){
  if(exponent<0){swpl_exception_raise_named("ValueError","pow() with integer base and negative exponent: use float base");return 0;}
  __int128 result=1, b=base;int64_t e=exponent;
  while(e>0){
    if(e&1){
      __int128 next=result*b;
      if(next>INT64_MAX||next<INT64_MIN){swpl_exception_raise_named("OverflowError","pow() result overflow");return 0;}
      result=next;
    }
    e>>=1;
    if(e){
      /* Remaining exponent is non-zero, so the squared factor (or a higher
         power of it) is multiplied in with |result| >= 1: if b*b already
         leaves int64 range the final result certainly overflows. */
      if(b>3037000499||b<-3037000499){swpl_exception_raise_named("OverflowError","pow() result overflow");return 0;}
      b*=b;
    }
  }
  return (int64_t)result;
}
int64_t swpl_pow_mod(int64_t base,int64_t exponent,int64_t modulus){
  if(modulus==0){swpl_exception_raise_named("ValueError","pow() 3rd argument cannot be 0");return 0;}
  if(exponent<0){
    /* Python >= 3.8: modular inverse via the extended Euclidean
       algorithm (all values bounded by 2^63, __int128 intermediates). */
    __int128 mod=modulus<0?-(__int128)modulus:(__int128)modulus;
    __int128 b=(((__int128)base)%mod+mod)%mod;
    __int128 old_r=b,r=mod,old_s=1,s=0;
    while(r!=0){__int128 q=old_r/r;__int128 t=r;r=old_r-q*r;old_r=t;t=s;s=old_s-q*s;old_s=t;}
    if(old_r!=1){swpl_exception_raise_named("ValueError","pow() base is not invertible for the given modulus");return 0;}
    __int128 inv=((old_s%mod)+mod)%mod;
    __int128 result=1%mod,e=-(__int128)exponent,cur=inv;
    while(e>0){if(e&1)result=result*cur%mod;cur=cur*cur%mod;e>>=1;}
    if(modulus<0&&result!=0)result-=mod;
    return (int64_t)result;
  }
  __int128 mod=modulus<0?-(__int128)modulus:(__int128)modulus;
  __int128 b=(((__int128)base)%mod+mod)%mod,result=1%mod,e=exponent;
  while(e>0){if(e&1)result=result*b%mod;b=b*b%mod;e>>=1;}
  if(modulus<0&&result!=0)result-=mod;
  return (int64_t)result;
}
static int64_t swpl_box_float_val(double d){int64_t bits;memcpy(&bits,&d,sizeof(bits));return swpl_any_box(SWPL_ANY_FLOAT,bits);}
static int swpl_any_numeric(SwplAnyValue *v,int64_t *iv,double *dv,int *is_float){
  if(!v)return 0;
  if(v->tag==SWPL_ANY_INT||v->tag==SWPL_ANY_BOOL){*iv=v->payload;*dv=(double)v->payload;*is_float=0;return 1;}
  if(v->tag==SWPL_ANY_FLOAT){memcpy(dv,&v->payload,sizeof(*dv));*iv=0;*is_float=1;return 1;}
  return 0;
}
int64_t swpl_pow_int_any(int64_t base,int64_t exponent);
int64_t swpl_pow_any(int64_t a,int64_t b){
  SwplAnyValue *va=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)a),*vb=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)b);
  int64_t ia,ib;double da,db;int fa,fb;
  if(!swpl_any_numeric(va,&ia,&da,&fa)||!swpl_any_numeric(vb,&ib,&db,&fb)){swpl_exception_raise_named("TypeError","pow() expects numeric arguments");return 0;}
  if(!fa&&!fb){
    if(ib<0)return swpl_pow_int_any(ia,ib);
    int64_t r=swpl_pow_int(ia,ib);if(swpl_exception_pending())return 0;return swpl_any_box(SWPL_ANY_INT,r);
  }
  return swpl_box_float_val(pow(da,db));
}
/* Static int/int pow: Python returns int for exponent >= 0 and float
 * for a negative exponent, so the result is dynamically boxed. */
int64_t swpl_pow_int_any(int64_t base,int64_t exponent){
  if(exponent<0){
    if(base==0){swpl_exception_raise_named("ZeroDivisionError","0.0 cannot be raised to a negative power");return 0;}
    return swpl_box_float_val(pow((double)base,(double)exponent));
  }
  int64_t r=swpl_pow_int(base,exponent);if(swpl_exception_pending())return 0;return swpl_any_box(SWPL_ANY_INT,r);
}
int64_t swpl_pow_mod_any(int64_t a,int64_t b,int64_t m){
  SwplAnyValue *va=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)a),*vb=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)b),*vm=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)m);
  int64_t ia,ib,im;double da,db,dm;int fa,fb,fm;
  if(!swpl_any_numeric(va,&ia,&da,&fa)||!swpl_any_numeric(vb,&ib,&db,&fb)||!swpl_any_numeric(vm,&im,&dm,&fm)||fa||fb||fm){swpl_exception_raise_named("TypeError","pow() with modulo expects integer arguments");return 0;}
  int64_t r=swpl_pow_mod(ia,ib,im);if(swpl_exception_pending())return 0;return swpl_any_box(SWPL_ANY_INT,r);
}
/* SWPL has no tuple type: tuple-shaped values (enumerate/zip/divmod
 * pairs, tuple literals) are lists flagged is_tuple so every printer
 * renders `(a, b)` / `(a,)` / `()` instead of `[a, b]`. All other list
 * operations (indexing, len, unpacking) see an ordinary list. */
static void swpl_mark_tuple_list(void *p){SwplNativeList*l=swpl_find_native_list(p);if(l)l->is_tuple=1;}
void swpl_list_mark_tuple(void *p){swpl_mark_tuple_list(p);}
/* Internal representation copies (widening/deep-boxing) must not change
 * the shape: a tuple-flagged source yields a tuple-flagged copy. */
void swpl_list_inherit_tuple(void *dst,void *src){SwplNativeList*d=swpl_find_native_list(dst);SwplNativeList*s=swpl_find_native_list(src);if(d&&s)d->is_tuple=s->is_tuple;}
static void *swpl_pair_list(int64_t x,int64_t y){void *l=swpl_list_new();if(!l)return NULL;swpl_list_push(l,x);swpl_list_push(l,y);swpl_mark_tuple_list(l);return l;}
void *swpl_divmod_int(int64_t a,int64_t b){
  if(!b){swpl_exception_raise_named("ZeroDivisionError","integer division or modulo by zero");return swpl_list_new();}
  int64_t q=swpl_floor_div_i64(a,b),r=swpl_floor_mod_i64(a,b);
  int64_t bq=swpl_any_box(SWPL_ANY_INT,q),br=swpl_any_box(SWPL_ANY_INT,r);
  return swpl_pair_list(bq,br);
}
void *swpl_divmod_f64(double a,double b){
  if(b==0.0){swpl_exception_raise_named("ZeroDivisionError","float division by zero");return swpl_list_new();}
  double q=floor(a/b),r=a-q*b;
  return swpl_pair_list(swpl_box_float_val(q),swpl_box_float_val(r));
}
void *swpl_divmod_any(int64_t a,int64_t b){
  SwplAnyValue *va=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)a),*vb=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)b);
  int64_t ia,ib;double da,db;int fa,fb;
  if(!swpl_any_numeric(va,&ia,&da,&fa)||!swpl_any_numeric(vb,&ib,&db,&fb)){swpl_exception_raise_named("TypeError","divmod() expects numeric arguments");void*l=swpl_list_new();return l;}
  if(!fa&&!fb)return swpl_divmod_int(ia,ib);
  return swpl_divmod_f64(da,db);
}
enum { SWPL_ELEM_INT=0,SWPL_ELEM_FLOAT=1,SWPL_ELEM_STR=2,SWPL_ELEM_ANY=3,SWPL_ELEM_BOOL=4 };
static int swpl_elem_truth(int64_t item,int mode){
  switch(mode){
    case SWPL_ELEM_FLOAT:{double d;memcpy(&d,&item,sizeof(d));return d!=0.0;}
    case SWPL_ELEM_STR:{const char*s=swpl_string_lookup(item);return s&&*s;}
    case SWPL_ELEM_ANY:return (int)swpl_any_truth(item);
    default:return item!=0;
  }
}
int64_t swpl_list_all_any_mode(void *list,int64_t mode){SwplNativeList*l=swpl_list_arg(list,"all() expects a list");if(!l)return 0;for(size_t i=0;i<l->len;i++)if(!swpl_elem_truth(l->items[i],(int)mode))return 0;return 1;}
int64_t swpl_list_any_any_mode(void *list,int64_t mode){SwplNativeList*l=swpl_list_arg(list,"any() expects a list");if(!l)return 0;for(size_t i=0;i<l->len;i++)if(swpl_elem_truth(l->items[i],(int)mode))return 1;return 0;}
static int64_t swpl_box_elem(int64_t item,int mode){
  /* Already-boxed values pass through unchanged: a list literal bound for
     a List<any> slot may carry boxed elements even when the static element
     mode says otherwise (e.g. set([1, 1, 2]) assigned to List<any>). */
  if(mode!=SWPL_ELEM_ANY&&swpl_find_any_value((const void*)(uintptr_t)(uint64_t)item))return item;
  switch(mode){
    case SWPL_ELEM_FLOAT:return swpl_any_box(SWPL_ANY_FLOAT,item);
    case SWPL_ELEM_STR:return swpl_any_box(SWPL_ANY_STR,item);
    case SWPL_ELEM_ANY:return item;
    case SWPL_ELEM_BOOL:return swpl_any_box(SWPL_ANY_BOOL,item!=0);
    default:return swpl_any_box(SWPL_ANY_INT,item);
  }
}
void *swpl_enumerate_list(void *list,int64_t mode,int64_t start){
  SwplNativeList*l=swpl_list_arg(list,"enumerate() expects a list");void*outer=swpl_list_new();if(!l||!outer)return outer;
  for(size_t i=0;i<l->len;i++){
    void*inner=swpl_list_new();if(!inner)break;
    swpl_mark_tuple_list(inner);
    int64_t counter;if(__builtin_add_overflow(start,(int64_t)i,&counter)){swpl_exception_raise_named("OverflowError","enumerate() counter overflow");break;}
    int64_t bi=swpl_box_elem(counter,SWPL_ELEM_INT),bv=swpl_box_elem(l->items[i],(int)mode);
    swpl_list_push(inner,bi);swpl_list_push(inner,bv);swpl_list_push(outer,(int64_t)(uintptr_t)inner);
    if(swpl_exception_pending())break;
  }
  return outer;
}
void *swpl_zip_lists(void *a,void *b,int64_t mode_a,int64_t mode_b,int64_t strict){
  SwplNativeList*la=swpl_list_arg(a,"zip() expects lists"),*lb=swpl_list_arg(b,"zip() expects lists");
  void*outer=swpl_list_new();if(!la||!lb||!outer)return outer;
  if(strict&&la->len!=lb->len){swpl_exception_raise_named("ValueError","zip() arguments do not have the same length");return outer;}
  size_t n=la->len<lb->len?la->len:lb->len;
  for(size_t i=0;i<n;i++){
    void*inner=swpl_list_new();if(!inner)break;
    swpl_mark_tuple_list(inner);
    swpl_list_push(inner,swpl_box_elem(la->items[i],(int)mode_a));
    swpl_list_push(inner,swpl_box_elem(lb->items[i],(int)mode_b));
    swpl_list_push(outer,(int64_t)(uintptr_t)inner);
    if(swpl_exception_pending())break;
  }
  return outer;
}
#define SWPL_BYTES_MAX (64*1024*1024)
void *swpl_bytes_from_int(int64_t n){
  if(n<0){swpl_exception_raise_named("ValueError","bytes() negative count");return swpl_list_new();}
  if(n>SWPL_BYTES_MAX){swpl_exception_raise_named("OverflowError","bytes() count too large");return swpl_list_new();}
  void*l=swpl_list_new();if(!l)return NULL;
  for(int64_t i=0;i<n;i++){swpl_list_push(l,0);if(swpl_exception_pending())break;}
  return l;
}
static int swpl_byte_value(int64_t item,int *out){
  SwplAnyValue*v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)item);
  int64_t val=(v&&v->tag!=SWPL_ANY_LIST&&v->tag!=SWPL_ANY_MAP&&v->tag!=SWPL_ANY_OBJECT)?(v->tag==SWPL_ANY_FLOAT?-1:v->payload):item;
  if(!v)val=item;
  if(val<0||val>255)return 0;
  *out=(int)val;
  return 1;
}
void *swpl_bytes_from_list(void *list){
  SwplNativeList*l=swpl_list_arg(list,"bytes() expects a list of ints");void*out=swpl_list_new();if(!l||!out)return out;
  if(l->len>SWPL_BYTES_MAX){swpl_exception_raise_named("OverflowError","bytes() too large");return out;}
  for(size_t i=0;i<l->len;i++){int byte=0;if(!swpl_byte_value(l->items[i],&byte)){swpl_exception_raise_named("ValueError","bytes() values must be integers in range(0, 256)");return out;}swpl_list_push(out,byte);if(swpl_exception_pending())return out;}
  return out;
}
void *swpl_bytes_from_str_id(int64_t id){
  const unsigned char*s=(const unsigned char*)swpl_string_lookup(id);void*out=swpl_list_new();if(!out)return NULL;
  if(!s){swpl_exception_raise_named("ValueError","bytes() expects a valid string");return out;}
  for(size_t i=0;s[i];i++){swpl_list_push(out,s[i]);if(swpl_exception_pending())break;}
  return out;
}
static int swpl_set_equal(int64_t a,int64_t b){
  SwplAnyValue*va=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)a),*vb=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)b);
  if(!va||!vb)return a==b;
  int64_t ia,ib;double da,db;int fa,fb;
  if(swpl_any_numeric(va,&ia,&da,&fa)&&swpl_any_numeric(vb,&ib,&db,&fb)){
    if(fa||fb)return da==db;
    return ia==ib;
  }
  if(va->tag!=vb->tag)return 0;
  if(va->tag==SWPL_ANY_STR){const char*x=swpl_string_lookup(va->payload),*y=swpl_string_lookup(vb->payload);return x&&y&&strcmp(x,y)==0;}
  if(va->tag==SWPL_ANY_NONE)return 1;
  return va->payload==vb->payload;
}
void *swpl_set_from_list(void *list,int64_t mode){
  SwplNativeList*l=swpl_list_arg(list,"set() expects a list");void*out=swpl_list_new();if(!l||!out)return out;
  SwplNativeList*ol=swpl_find_native_list(out);
  for(size_t i=0;i<l->len;i++){
    int64_t boxed=swpl_box_elem(l->items[i],(int)mode);int seen=0;
    if(ol)for(size_t j=0;j<ol->len;j++)if(swpl_set_equal(ol->items[j],boxed)){seen=1;break;}
    if(!seen)swpl_list_push(out,boxed);
    if(swpl_exception_pending())break;
  }
  return out;
}
void *swpl_dict_copy_typed(void *map,int64_t value_mode){
  SwplNativeMap*m=swpl_find_native_map(map)?(SwplNativeMap*)map:NULL;
  void*out=swpl_map_new();SwplNativeMap*om=swpl_find_native_map(out);
  if(!m||!om)return out;
  if(m->key_kind==2)om->key_kind=2;
  for(size_t i=0;i<m->cap;i++){
    if(!m->entries[i].used)continue;
    int64_t val=swpl_box_elem(m->entries[i].value,(int)value_mode);
    if(m->key_kind==2)swpl_map_set_str(om,m->entries[i].key,val);else swpl_map_set(om,m->entries[i].key,val);
    if(swpl_exception_pending())break;
  }
  return out;
}
/* ---- dict receiver methods (get/pop/setdefault/keys/values/items/...) ---- */
static void swpl_retain_heap_value(int64_t value){SwplObject*o=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)value);if(o)swpl_object_retain(o);}
static int64_t swpl_map_get_or_key(void *map,int64_t key,int64_t fallback,unsigned char kind){
  SwplNativeMap*m=swpl_find_native_map(map)?(SwplNativeMap*)map:NULL;
  if(!m){swpl_exception_raise_named("TypeError","map operation on null value");return fallback;}
  size_t at=swpl_map_find_key(m,key,kind);
  if(at==SIZE_MAX)return fallback;
  int64_t value=m->entries[at].value;swpl_retain_heap_value(value);return value;
}
int64_t swpl_map_get_or(void *map,int64_t key,int64_t fallback){return swpl_map_get_or_key(map,key,fallback,1);}
int64_t swpl_map_get_or_str(void *map,int64_t key,int64_t fallback){return swpl_map_get_or_key(map,key,fallback,2);}
static int64_t swpl_map_pop_or_key(void *map,int64_t key,int64_t fallback,unsigned char kind){
  SwplNativeMap*m=swpl_find_native_map(map)?(SwplNativeMap*)map:NULL;
  if(!m){swpl_exception_raise_named("TypeError","map operation on null value");return fallback;}
  size_t at=swpl_map_find_key(m,key,kind);
  if(at==SIZE_MAX)return fallback;
  int64_t value=m->entries[at].value;swpl_retain_heap_value(value);
  swpl_map_remove_key(m,key,kind);return value;
}
int64_t swpl_map_pop_or(void *map,int64_t key,int64_t fallback){return swpl_map_pop_or_key(map,key,fallback,1);}
int64_t swpl_map_pop_or_str(void *map,int64_t key,int64_t fallback){return swpl_map_pop_or_key(map,key,fallback,2);}
static int64_t swpl_map_setdefault_key(void *map,int64_t key,int64_t fallback,unsigned char kind){
  SwplNativeMap*m=swpl_find_native_map(map)?(SwplNativeMap*)map:NULL;
  if(!m){swpl_exception_raise_named("TypeError","map operation on null value");return fallback;}
  size_t at=swpl_map_find_key(m,key,kind);
  if(at!=SIZE_MAX){int64_t value=m->entries[at].value;swpl_retain_heap_value(value);return value;}
  swpl_map_set_key(m,key,fallback,kind);
  if(!swpl_exception_pending())swpl_retain_heap_value(fallback);
  return fallback;
}
int64_t swpl_map_setdefault(void *map,int64_t key,int64_t fallback){return swpl_map_setdefault_key(map,key,fallback,1);}
int64_t swpl_map_setdefault_str(void *map,int64_t key,int64_t fallback){return swpl_map_setdefault_key(map,key,fallback,2);}
void swpl_map_clear(void *map){
  SwplNativeMap*m=swpl_find_native_map(map)?(SwplNativeMap*)map:NULL;
  if(!m){swpl_exception_raise_named("TypeError","map operation on null value");return;}
  for(size_t i=0;i<m->cap;i++)if(m->entries[i].used){
    SwplObject*removed=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)m->entries[i].value);
    if(removed&&removed->ref_count)removed->ref_count--;
  }
  memset(m->entries,0,m->cap*sizeof(SwplMapEntry));m->len=0;m->key_kind=0;
}
void *swpl_map_copy_raw(void *map){
  SwplNativeMap*m=swpl_find_native_map(map)?(SwplNativeMap*)map:NULL;
  void*out=swpl_map_new();SwplNativeMap*om=swpl_find_native_map(out);
  if(!m||!om)return out;
  om->key_kind=m->key_kind;
  unsigned char kind=m->key_kind?m->key_kind:1;
  for(size_t i=0;i<m->cap;i++){
    if(!m->entries[i].used)continue;
    swpl_map_set_key(om,m->entries[i].key,m->entries[i].value,kind);
    if(swpl_exception_pending())break;
  }
  return out;
}
void *swpl_map_keys_list(void *map){
  SwplNativeMap*m=swpl_find_native_map(map)?(SwplNativeMap*)map:NULL;
  void*out=swpl_list_new();if(!m||!out)return out;
  for(size_t i=0;i<m->cap;i++)if(m->entries[i].used){swpl_list_push(out,m->entries[i].key);if(swpl_exception_pending())break;}
  return out;
}
void *swpl_map_values_list(void *map){
  SwplNativeMap*m=swpl_find_native_map(map)?(SwplNativeMap*)map:NULL;
  void*out=swpl_list_new();if(!m||!out)return out;
  for(size_t i=0;i<m->cap;i++)if(m->entries[i].used){swpl_list_push(out,m->entries[i].value);if(swpl_exception_pending())break;}
  return out;
}
static void *swpl_map_pair_boxed(int64_t key,int64_t value,int64_t key_mode,int64_t value_mode){
  void*inner=swpl_list_new();if(!inner)return NULL;
  swpl_list_push(inner,swpl_box_elem(key,(int)key_mode));
  if(!swpl_exception_pending())swpl_list_push(inner,swpl_box_elem(value,(int)value_mode));
  return inner;
}
void *swpl_map_items_list(void *map,int64_t key_mode,int64_t value_mode){
  SwplNativeMap*m=swpl_find_native_map(map)?(SwplNativeMap*)map:NULL;
  void*out=swpl_list_new();if(!m||!out)return out;
  for(size_t i=0;i<m->cap;i++)if(m->entries[i].used){
    void*inner=swpl_map_pair_boxed(m->entries[i].key,m->entries[i].value,key_mode,value_mode);
    if(!inner)break;
    swpl_list_push(out,(int64_t)(uintptr_t)inner);
    if(swpl_exception_pending())break;
  }
  return out;
}
void *swpl_map_popitem_list(void *map,int64_t key_mode,int64_t value_mode){
  SwplNativeMap*m=swpl_find_native_map(map)?(SwplNativeMap*)map:NULL;
  if(!m){swpl_exception_raise_named("TypeError","map operation on null value");return NULL;}
  if(m->len==0){swpl_exception_raise_named("KeyError","popitem(): dictionary is empty");return NULL;}
  size_t at=SIZE_MAX;
  for(size_t i=m->cap;i>0;i--)if(m->entries[i-1].used){at=i-1;break;}
  if(at==SIZE_MAX){swpl_exception_raise_named("KeyError","popitem(): dictionary is empty");return NULL;}
  unsigned char kind=m->key_kind?m->key_kind:1;
  int64_t key=m->entries[at].key,value=m->entries[at].value;
  swpl_retain_heap_value(value);
  swpl_map_remove_key(m,key,kind);
  if(swpl_exception_pending())return NULL;
  return swpl_map_pair_boxed(key,value,key_mode,value_mode);
}
void *swpl_map_fromkeys_list(void *keys,int64_t value,int64_t key_mode){
  SwplNativeList*l=swpl_find_native_list(keys);
  void*out=swpl_map_new();SwplNativeMap*om=swpl_find_native_map(out);
  if(!l||!om)return out;
  unsigned char kind=1;
  if(key_mode==2)kind=2;
  else if(key_mode==3&&l->len){
    SwplAnyValue*v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)l->items[0]);
    kind=(v&&v->tag==SWPL_ANY_STR)?2:1;
  }
  if(l->len)om->key_kind=kind;
  for(size_t i=0;i<l->len;i++){
    int64_t key=l->items[i];
    if(key_mode==3){SwplAnyValue*v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)key);if(v)key=v->payload;}
    swpl_map_set_key(om,key,value,kind);
    if(swpl_exception_pending())break;
  }
  return out;
}
/* ---- str.translate / str.maketrans ---- */
void *swpl_str_maketrans_id(int64_t from_id,int64_t to_id,int64_t del_id){
  const unsigned char *from=(const unsigned char*)swpl_string_lookup(from_id);
  const unsigned char *to=(const unsigned char*)swpl_string_lookup(to_id);
  const unsigned char *del=(const unsigned char*)swpl_string_lookup(del_id);
  void*out=swpl_map_new();SwplNativeMap*om=swpl_find_native_map(out);
  if(!from||!to||!del||!om){if(!swpl_exception_pending())swpl_exception_raise_named("TypeError","maketrans expects str arguments");return out;}
  size_t fl=strlen((const char*)from),tl=strlen((const char*)to),dl=strlen((const char*)del);
  size_t fp=0,tp=0;
  om->key_kind=1;
  while(fp<fl&&tp<tl){
    uint32_t fc,tc;size_t fw,tw;swpl_decode_cp(from,fl,fp,&fc,&fw);swpl_decode_cp(to,tl,tp,&tc,&tw);fp+=fw;tp+=tw;
    swpl_map_set_key(om,(int64_t)fc,swpl_any_box(SWPL_ANY_INT,(int64_t)tc),1);
    if(swpl_exception_pending())return out;
  }
  if(fp<fl||tp<tl){swpl_exception_raise_named("ValueError","maketrans: lengths of arguments must be equal");return out;}
  size_t dp=0;
  while(dp<dl){uint32_t dc;size_t dw;swpl_decode_cp(del,dl,dp,&dc,&dw);dp+=dw;swpl_map_set_key(om,(int64_t)dc,swpl_any_box(SWPL_ANY_NONE,0),1);if(swpl_exception_pending())break;}
  return out;
}
void *swpl_str_maketrans_map_id(void *map,int64_t mode){
  SwplNativeMap*m=swpl_find_native_map(map)?(SwplNativeMap*)map:NULL;
  void*out=swpl_map_new();SwplNativeMap*om=swpl_find_native_map(out);
  if(!m||!om)return out;
  om->key_kind=1;
  for(size_t i=0;i<m->cap;i++){
    if(!m->entries[i].used)continue;
    int64_t key=m->entries[i].key;
    if(mode==3){SwplAnyValue*v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)key);if(v)key=v->payload;}
    int64_t val=swpl_box_elem(m->entries[i].value,(int)mode);
    swpl_map_set_key(om,key,val,1);
    if(swpl_exception_pending())break;
  }
  return out;
}
int64_t swpl_str_translate_id(int64_t id,void *map,int64_t mode){
  const unsigned char *text=(const unsigned char*)swpl_string_lookup(id);
  SwplNativeMap*m=swpl_find_native_map(map)?(SwplNativeMap*)map:NULL;
  if(!text||!m){swpl_exception_raise_named("TypeError","translate expects a string and a mapping");return -1;}
  size_t len=strlen((const char*)text);
  SwplStrBuf out;memset(&out,0,sizeof(out));
  size_t pos=0;
  while(pos<len){
    uint32_t cp;size_t w;swpl_decode_cp(text,len,pos,&cp,&w);
    size_t at=swpl_map_find_key(m,(int64_t)cp,1);
    if(at==SIZE_MAX){
      if(!swpl_sb_putn(&out,(const char*)text+pos,w))goto translate_fail;
    }else{
      int64_t raw=m->entries[at].value;
      if(mode==3){
        SwplAnyValue*v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)raw);
        if(!v){if(!swpl_sb_put_cp(&out,(uint32_t)raw))goto translate_fail;}
        else if(v->tag==SWPL_ANY_NONE){}
        else if(v->tag==SWPL_ANY_INT||v->tag==SWPL_ANY_BOOL){if(!swpl_sb_put_cp(&out,(uint32_t)v->payload))goto translate_fail;}
        else if(v->tag==SWPL_ANY_STR){const char*s=swpl_string_lookup(v->payload);if(!s||!swpl_sb_puts(&out,s))goto translate_fail;}
        else{swpl_exception_raise_named("TypeError","character mapping must be int, str, or None");goto translate_fail2;}
      }else if(mode==2){
        const char*s=swpl_string_lookup(raw);
        if(!s){swpl_exception_raise_named("TypeError","character mapping must be a string");goto translate_fail2;}
        if(!swpl_sb_puts(&out,s))goto translate_fail;
      }else if(mode==4){
        if(raw&&!swpl_sb_put_cp(&out,(uint32_t)raw))goto translate_fail;
      }else if(mode==0){
        if(!swpl_sb_put_cp(&out,(uint32_t)raw))goto translate_fail;
      }else{
        swpl_exception_raise_named("TypeError","character mapping must be int or str");goto translate_fail2;
      }
      if(swpl_exception_pending())goto translate_fail2;
    }
    pos+=w;
  }
  return swpl_sb_store(&out);
translate_fail:
  free(out.buf);
  if(!swpl_exception_pending())swpl_exception_raise_named("MemoryError","unable to build translated string");
  return -1;
translate_fail2:
  free(out.buf);
  return -1;
}
int64_t swpl_any_id(int64_t value){
  SwplAnyValue *v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  if(!v)return value;
  switch(v->tag){
    case SWPL_ANY_INT:case SWPL_ANY_BOOL:case SWPL_ANY_FLOAT:return v->payload;
    case SWPL_ANY_STR:return v->payload;
    case SWPL_ANY_NONE:return 0;
    case SWPL_ANY_LIST:case SWPL_ANY_MAP:case SWPL_ANY_FUNCTION:case SWPL_ANY_OBJECT:
      return (int64_t)(uintptr_t)(void*)v->payload;
    default:return (int64_t)(uintptr_t)(void*)v;
  }
}
void *swpl_bytes_from_any(int64_t value){
  SwplAnyValue*v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  if(!v){
    /* Unboxed raw value: a small non-negative int is a count; anything
       else cannot be a valid string id here, so treat as count. */
    return swpl_bytes_from_int(value);
  }
  switch(v->tag){
    case SWPL_ANY_INT:case SWPL_ANY_BOOL:return swpl_bytes_from_int(v->payload);
    case SWPL_ANY_STR:return swpl_bytes_from_str_id(v->payload);
    case SWPL_ANY_LIST:return swpl_bytes_from_list((void*)(uintptr_t)(uint64_t)v->payload);
    default:swpl_exception_raise_named("TypeError","bytes() expects an int, str, or list of ints");return swpl_list_new();
  }
}
int64_t swpl_any_callable(int64_t value){SwplAnyValue*v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);return v&&v->tag==SWPL_ANY_FUNCTION?1:0;}
int64_t swpl_object_callable(int64_t object_value){
  SwplObject*o=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)object_value);if(!o||!o->klass||!o->klass->vtable)return 0;
  const SwplVTable*vt=o->klass->vtable;
  for(size_t i=0;i<vt->method_count;i++){const char*n=vt->method_names?vt->method_names[i]:NULL;if(n&&(!strcmp(n,"__call__")||!strcmp(n,"call")))return 1;}
  return 0;
}
int64_t swpl_gc_collect_count(void){size_t before=live_count;swpl_gc_collect();return before>=live_count?(int64_t)(before-live_count):0;}
/* swpl_gc_live_objects() is defined once near swpl_gc_collect() (size_t return). */
int64_t swpl_breakpoint(void){swpl_exception_raise_named("RuntimeError","breakpoint(): SWPL has no interactive debugger");return 0;}
/* Fixed-mode wrappers for the dynamic (untyped) codegen path, where list
   elements are always boxed `any` values (mode SWPL_ELEM_ANY = 3). */
int64_t swpl_repr_str_plain(int64_t id){return swpl_repr_str_id(id,0);}
int64_t swpl_ascii_str_id(int64_t id){return swpl_repr_str_id(id,1);}
int64_t swpl_list_all_any(void *list){return swpl_list_all_any_mode(list,3);}
int64_t swpl_list_any_any(void *list){return swpl_list_any_any_mode(list,3);}
void *swpl_enumerate_any(void *list,int64_t start){return swpl_enumerate_list(list,3,start);}
void *swpl_zip_any(void *a,void *b,int64_t strict){return swpl_zip_lists(a,b,3,3,strict);}
void *swpl_set_any(void *list){return swpl_set_from_list(list,3);}
void *swpl_any_unbox_map(int64_t value){
  SwplAnyValue *v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  if(!v)return (void*)(uintptr_t)(uint64_t)value;
  if(v->tag!=SWPL_ANY_MAP){swpl_exception_raise_named("TypeError","dict() expects a map");return NULL;}
  return (void*)(uintptr_t)(uint64_t)v->payload;
}
void *swpl_dict_copy_any(int64_t value){
  void *m=swpl_any_unbox_map(value);if(!m)return swpl_map_new();
  return swpl_dict_copy_typed(m,3);
}
double swpl_round_ndigits_f64(double v,int64_t nd){
  if(nd>308){swpl_exception_raise_named("OverflowError","round() ndigits too large");return v;}
  if(nd<-308){swpl_exception_raise_named("OverflowError","round() ndigits too small");return v;}
  double f=pow(10.0,(double)nd);return nearbyint(v*f)/f;
}
int64_t swpl_round_ndigits_any(int64_t value,int64_t nd){
  SwplAnyValue *v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  if(!v){swpl_exception_raise_named("TypeError","round() expects a number");return 0;}
  if(v->tag==SWPL_ANY_FLOAT){double d;memcpy(&d,&v->payload,sizeof(d));return swpl_box_float_val(swpl_round_ndigits_f64(d,nd));}
  if(v->tag==SWPL_ANY_INT||v->tag==SWPL_ANY_BOOL)return swpl_any_box(SWPL_ANY_INT,swpl_round_ndigits_int(v->payload,nd));
  swpl_exception_raise_named("TypeError","round() expects a number");return 0;
}
/* round(x) without ndigits on a dynamic value: Python returns int. */
int64_t swpl_round_any(int64_t value){
  SwplAnyValue *v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  if(!v){swpl_exception_raise_named("TypeError","round() expects a number");return 0;}
  if(v->tag==SWPL_ANY_FLOAT){double d;memcpy(&d,&v->payload,sizeof(d));if(isnan(d)){swpl_exception_raise_named("ValueError","cannot convert float NaN to integer");return 0;}if(isinf(d)){swpl_exception_raise_named("OverflowError","cannot convert float infinity to integer");return 0;}return swpl_any_box(SWPL_ANY_INT,(int64_t)nearbyint(d));}
  if(v->tag==SWPL_ANY_INT||v->tag==SWPL_ANY_BOOL)return swpl_any_box(SWPL_ANY_INT,v->payload);
  swpl_exception_raise_named("TypeError","round() expects a number");return 0;
}
int64_t swpl_round_ndigits_int(int64_t v,int64_t nd){
  if(nd>=0)return v;
  if(nd<-18)return v>0||v<0?0:0;
  __int128 f=1;for(int64_t i=0;i<-nd;i++)f*=10;
  __int128 q=(__int128)v/f,r=(__int128)v%f;
  if(r<0)r=-r;
  if(2*r>f||(2*r==f&&(q&1)))q+=(v<0?-1:1);
  return (int64_t)(q*f);
}
void swpl_print_str_no_nl(int64_t id){const char*s=swpl_string_lookup(id);if(s)fputs(s,stdout);else swpl_exception_raise_named("RuntimeError","invalid string identifier during print");}
void swpl_print_newline(void){putchar('\n');}
/* ---- format(value, spec): Python format-spec subset ---- */
typedef struct SwplFmtSpec{char fill;char align;char sign;int alt;int zero;int comma;int64_t width;int64_t prec;char type;} SwplFmtSpec;
static void swpl_parse_fmt(const char *spec,SwplFmtSpec *f){
  memset(f,0,sizeof(*f));f->fill=' ';f->prec=-1;f->width=-1;
  size_t i=0,n=strlen(spec);
  if(n>=2&&(spec[1]=='<'||spec[1]=='>'||spec[1]=='='||spec[1]=='^')){f->fill=spec[0];f->align=spec[1];i=2;}
  else if(n>=1&&(spec[0]=='<'||spec[0]=='>'||spec[0]=='='||spec[0]=='^')){f->align=spec[0];i=1;}
  if(i<n&&(spec[i]=='+'||spec[i]=='-'||spec[i]==' ')){f->sign=spec[i];i++;}
  if(i<n&&spec[i]=='#'){f->alt=1;i++;}
  if(i<n&&spec[i]=='0'){f->zero=1;i++;}
  if(i<n&&spec[i]==','){f->comma=1;i++;}
  int64_t w=0;int any=0;while(i<n&&spec[i]>='0'&&spec[i]<='9'){w=w*10+(spec[i]-'0');i++;any=1;}
  if(any)f->width=w;
  if(i<n&&spec[i]=='.'){i++;int64_t p=0;while(i<n&&spec[i]>='0'&&spec[i]<='9'){p=p*10+(spec[i]-'0');i++;}f->prec=p;}
  if(i<n)f->type=spec[i];
}
static char *swpl_dup_range(const char *s,size_t n){char*b=(char*)malloc(n+1);if(!b)return NULL;memcpy(b,s,n);b[n]='\0';return b;}
static char *swpl_group_commas(const char *core){
  /* insert commas into integer part (before '.'/'e'/'%'/'inf'/'nan') */
  size_t start=0;if(core[start]=='-'||core[start]=='+'||core[start]==' ')start++;
  size_t end=start;while(core[end]&&core[end]!='.'&&core[end]!='e'&&core[end]!='E'&&core[end]!='%')end++;
  size_t digits=end-start;if(digits<=3)return swpl_dup_range(core,strlen(core));
  size_t groups=(digits+2)/3;size_t out_len=strlen(core)+groups-1;
  char*out=(char*)malloc(out_len+1);if(!out)return NULL;size_t pos=0;
  memcpy(out,core,start);pos=start;
  for(size_t i=0;i<digits;i++){
    if(i&&((digits-i)%3==0))out[pos++]=',';
    out[pos++]=core[start+i];
  }
  strcpy(out+pos,core+end);return out;
}
static int64_t swpl_apply_pad(char *core,SwplFmtSpec *f,int numeric){
  size_t len=strlen(core);
  if(f->width<=0||(size_t)f->width<=len){int64_t id=swpl_string_store_owned(core);return id;}
  size_t pad=(size_t)f->width-len;char fill=f->fill;char align=f->align;
  if(numeric&&f->zero&&align==0)align='=';
  if(align==0)align=numeric?'>':'<';
  if(align=='='&&numeric){
    size_t at=0;if(core[at]=='-'||core[at]=='+'||core[at]==' ')at++;
    if(core[at]=='0'&&(core[at+1]=='x'||core[at+1]=='X'||core[at+1]=='o'||core[at+1]=='b'))at+=2;
    char *out=(char*)malloc(len+pad+1);if(!out){free(core);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}
    memcpy(out,core,at);memset(out+at,'0',pad);memcpy(out+at+pad,core+at,len-at+1);free(core);return swpl_string_store_owned(out);
  }
  if(numeric&&f->zero&&(align=='>'||align=='<'||align=='^')&&f->fill==' ')fill='0';
  char *out=(char*)malloc(len+pad+1);if(!out){free(core);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}
  if(align=='<'){memcpy(out,core,len);memset(out+len,fill,pad);out[len+pad]='\0';}
  else if(align=='^'){size_t left=pad/2,right=pad-left;memset(out,fill,left);memcpy(out+left,core,len);memset(out+left+len,fill,right);out[len+pad]='\0';}
  else{memset(out,fill,pad);memcpy(out+pad,core,len+1);}
  free(core);return swpl_string_store_owned(out);
}
static char *swpl_snprintf_float(double d,SwplFmtSpec *f,char type){
  char fmt[32];size_t p=0;fmt[p++]='%';
  if(f->sign=='+'||f->sign==' ')fmt[p++]=f->sign;
  if(f->alt)fmt[p++]='#';
  if(f->prec>=0){p+=(size_t)snprintf(fmt+p,sizeof(fmt)-p,".%lld",(long long)f->prec);}
  fmt[p++]=type;fmt[p]='\0';
  char buf[512];int n=snprintf(buf,sizeof(buf),fmt,d);
  if(n<0)return NULL;
  char *core=swpl_dup_range(buf,(size_t)n);
  if(f->comma&&core){char *g=swpl_group_commas(core);if(g){free(core);core=g;}}
  return core;
}
static int64_t swpl_format_int_core(int64_t v,SwplFmtSpec *f){
  char type=f->type?f->type:'d';
  if(type=='c'){
    int64_t cid=swpl_chr_id(v);if(cid<0)return -1;const char*s=swpl_string_lookup(cid);if(!s)return -1;
    char *core=swpl_dup_range(s,strlen(s));if(!core)goto mem;return swpl_apply_pad(core,f,0);
  }
  if(type=='s'){
    int64_t id=swpl_int_to_str_id(v);const char*s=swpl_string_lookup(id);if(!s)return -1;
    char *core=swpl_dup_range(s,strlen(s));if(!core)goto mem;return swpl_apply_pad(core,f,0);
  }
  if(type=='e'||type=='E'||type=='f'||type=='F'||type=='g'||type=='G'||type=='%'){
    char *core=NULL;
    if(type=='%'){core=swpl_snprintf_float((double)v*100.0,f,'f');if(core){size_t n=strlen(core);char*nb=(char*)realloc(core,n+2);if(nb){core=nb;core[n]='%';core[n+1]='\0';}}}
    else core=swpl_snprintf_float((double)v,f,type);
    if(!core)goto mem;
    return swpl_apply_pad(core,f,1);
  }
  if(type!='d'&&type!='b'&&type!='o'&&type!='x'&&type!='X'){swpl_exception_raise_named("ValueError","Unknown format code for integer");return -1;}
  uint64_t mag=v<0?(uint64_t)(-(v+1))+1:(uint64_t)v;
  int base=type=='b'?2:type=='o'?8:type=='d'?10:16;
  char dig[66];int nd=0;const char *ds=type=='X'?"0123456789ABCDEF":"0123456789abcdef";
  if(!mag)dig[nd++]='0';
  while(mag){dig[nd++]=ds[mag%(uint64_t)base];mag/=(uint64_t)base;}
  for(int i=0;i<nd/2;i++){char t=dig[i];dig[i]=dig[nd-1-i];dig[nd-1-i]=t;}
  int64_t prec=f->prec>0?f->prec:nd;
  size_t cap=(size_t)prec+8;char *core=(char*)malloc(cap);if(!core)goto mem;
  size_t pos=0;
  if(v<0)core[pos++]='-';else if(f->sign=='+')core[pos++]='+';else if(f->sign==' ')core[pos++]=' ';
  if(f->alt&&type!='d'){core[pos++]='0';core[pos++]=type=='x'?'x':type=='X'?'X':type=='o'?'o':'b';}
  for(int64_t i=nd;i<prec;i++)core[pos++]='0';
  memcpy(core+pos,dig,(size_t)nd);pos+=(size_t)nd;core[pos]='\0';
  if(f->comma&&type=='d'){char *g=swpl_group_commas(core);if(g){free(core);core=g;}}
  return swpl_apply_pad(core,f,1);
mem:swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;
}
int64_t swpl_format_i64(int64_t v,int64_t spec_id){
  const char *spec=swpl_string_lookup(spec_id);if(!spec){swpl_exception_raise_named("ValueError","format() expects a valid format string");return -1;}
  SwplFmtSpec f;swpl_parse_fmt(spec,&f);return swpl_format_int_core(v,&f);
}
int64_t swpl_format_f64(double v,int64_t spec_id){
  const char *spec=swpl_string_lookup(spec_id);if(!spec){swpl_exception_raise_named("ValueError","format() expects a valid format string");return -1;}
  SwplFmtSpec f;swpl_parse_fmt(spec,&f);
  char type=f.type;
  if(type=='s'){int64_t id=swpl_float_to_str_id(v);const char*s=swpl_string_lookup(id);if(!s)return -1;char*core=swpl_dup_range(s,strlen(s));if(!core){swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}return swpl_apply_pad(core,&f,0);}
  if(type=='d'||type=='b'||type=='o'||type=='x'||type=='X'||type=='c'){swpl_exception_raise_named("ValueError","Unknown format code for float");return -1;}
  if(type=='%'){char *core=swpl_snprintf_float(v*100.0,&f,'f');if(!core){swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}size_t n=strlen(core);char*nb=(char*)realloc(core,n+2);if(!nb){free(core);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}core=nb;core[n]='%';core[n+1]='\0';return swpl_apply_pad(core,&f,1);}
  if(type){
    char *core=swpl_snprintf_float(v,&f,type);if(!core){swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}
    return swpl_apply_pad(core,&f,1);
  }
  if(f.prec>=0){
    char *core=swpl_snprintf_float(v,&f,'g');if(!core){swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}
    if(!strpbrk(core,".eEnN")&&isfinite(v)){size_t n=strlen(core);char*nb=(char*)realloc(core,n+3);if(nb){core=nb;core[n]='.';core[n+1]='0';core[n+2]='\0';}}
    return swpl_apply_pad(core,&f,1);
  }
  int64_t id=swpl_float_to_str_id(v);const char*s=swpl_string_lookup(id);if(!s)return -1;
  char *core=swpl_dup_range(s,strlen(s));if(!core){swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}
  if(f.comma){char*g=swpl_group_commas(core);if(g){free(core);core=g;}}
  if(f.sign=='+'||f.sign==' '){
    size_t n=strlen(core);char*nb=(char*)malloc(n+2);if(!nb){free(core);swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}
    nb[0]=(core[0]=='-'?'-':f.sign);if(core[0]=='-'){memcpy(nb+1,core,n+1);}else{memcpy(nb+1,core,n+1);}free(core);core=nb;
  }
  return swpl_apply_pad(core,&f,1);
}
int64_t swpl_format_str_id(int64_t text_id,int64_t spec_id){
  const char *text=swpl_string_lookup(text_id);const char *spec=swpl_string_lookup(spec_id);
  if(!text||!spec){swpl_exception_raise_named("ValueError","format() expects valid strings");return -1;}
  SwplFmtSpec f;swpl_parse_fmt(spec,&f);
  if(f.type&&f.type!='s'){swpl_exception_raise_named("ValueError","Unknown format code for string");return -1;}
  size_t n=strlen(text);
  if(f.prec>=0){
    size_t cp=0,pos=0;while(text[pos]&&cp<(size_t)f.prec){size_t w=swpl_utf8_codepoint_width((const unsigned char*)text+pos);if(!w)break;pos+=w;cp++;}
    n=pos;
  }
  char *core=swpl_dup_range(text,n);if(!core){swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}
  return swpl_apply_pad(core,&f,0);
}
int64_t swpl_format_bool(int64_t v,int64_t spec_id){
  const char *spec=swpl_string_lookup(spec_id);
  if(spec){SwplFmtSpec f;swpl_parse_fmt(spec,&f);if(f.type=='d'||f.type=='b'||f.type=='o'||f.type=='x'||f.type=='X')return swpl_format_int_core(v?1:0,&f);}
  int64_t id=swpl_bool_to_str_id(v);const char*s=swpl_string_lookup(id);if(!s)return -1;
  return swpl_format_str_id(id,spec_id);
}
int64_t swpl_format_any(int64_t value,int64_t spec_id){
  SwplAnyValue *v=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
  if(!v)return swpl_format_i64(value,spec_id);
  switch(v->tag){
    case SWPL_ANY_INT:return swpl_format_i64(v->payload,spec_id);
    case SWPL_ANY_BOOL:return swpl_format_bool(v->payload,spec_id);
    case SWPL_ANY_FLOAT:{double d;memcpy(&d,&v->payload,sizeof(d));return swpl_format_f64(d,spec_id);}
    case SWPL_ANY_STR:return swpl_format_str_id(v->payload,spec_id);
    default:{
      int64_t id=swpl_any_py_str_inner(value,0);if(id<0)return -1;return swpl_format_str_id(id,spec_id);
    }
  }
}
/* ---- list method batch: copy/extend/pop_at/insert/remove/index/count/clear/reverse/sort ---- */
static int swpl_list_item_equal(int64_t a,int64_t b,int64_t mode){
  if(mode==3)return swpl_any_binary(a,b,8)==1;
  if(mode==2){const char *x=swpl_string_lookup(a),*y=swpl_string_lookup(b);return x&&y&&strcmp(x,y)==0;}
  if(mode==1){double x,y;memcpy(&x,&a,8);memcpy(&y,&b,8);return x==y;}
  return a==b;
}
void *swpl_list_copy_raw(void *list){
  SwplNativeList *l=swpl_list_arg(list,"copy() expects a list");if(!l)return NULL;
  void *out=swpl_list_new();if(!out)return NULL;
  for(size_t i=0;i<l->len;i++){swpl_list_push(out,l->items[i]);if(swpl_exception_pending())break;}
  return out;
}
void swpl_list_extend_raw(void *dst,void *src){
  SwplNativeList *d=swpl_list_arg(dst,"extend() expects a list");
  SwplNativeList *s=swpl_list_arg(src,"extend() expects a list argument");
  if(!d||!s)return;
  size_t n=s->len;
  int64_t *snapshot=NULL;
  if(s==d){snapshot=(int64_t*)malloc(n*sizeof(int64_t));if(!snapshot){swpl_exception_raise_named("MemoryError","unable to copy list");return;}memcpy(snapshot,s->items,n*sizeof(int64_t));s->items=snapshot;}
  for(size_t i=0;i<n;i++)swpl_list_push(dst,s==d?snapshot[i]:s->items[i]);
  if(s==d)free(snapshot);
}
void *swpl_list_concat_raw(void *a,void *b){
  void *out=swpl_list_copy_raw(a);if(swpl_exception_pending())return out;
  swpl_list_extend_raw(out,b);return out;
}
void *swpl_map_merge_raw(void *a,void *b){
  void *out=swpl_map_copy_raw(a);if(swpl_exception_pending())return out;
  swpl_map_update(out,b);return out;
}
void swpl_list_extend_mode(void *dst,void *src,int64_t mode,int64_t src_tag,int64_t dst_tag){
  SwplNativeList *d=swpl_list_arg(dst,"extend() expects a list");
  SwplNativeList *s=swpl_list_arg(src,"extend() expects a list argument");
  if(!d||!s)return;
  size_t n=s->len;
  int64_t *snapshot=NULL;
  if(n){snapshot=(int64_t*)malloc(n*sizeof(int64_t));if(!snapshot){swpl_exception_raise_named("MemoryError","unable to copy list");return;}memcpy(snapshot,s->items,n*sizeof(int64_t));}
  for(size_t i=0;i<n;i++){int64_t converted=swpl_convert_copied_value(snapshot[i],mode,src_tag,dst_tag);if(swpl_exception_pending())break;swpl_list_push(dst,converted);}
  free(snapshot);
}
int64_t swpl_list_pop_at(void *list,int64_t index){
  SwplNativeList *l=swpl_list_arg(list,"pop() expects a list");if(!l)return 0;
  if(!l->len){swpl_exception_raise_named("IndexError","pop from empty list");return 0;}
  int64_t i=index<0?index+(int64_t)l->len:index;
  if(i<0||(uint64_t)i>=l->len){swpl_exception_raise_named("IndexError","pop index out of range");return 0;}
  int64_t v=l->items[i];
  memmove(l->items+i,l->items+i+1,(l->len-(size_t)i-1)*sizeof(int64_t));
  l->len--;
  return v;
}
void swpl_list_insert_at(void *list,int64_t index,int64_t value){
  SwplNativeList *l=swpl_list_arg(list,"insert() expects a list");if(!l)return;
  int64_t i=index<0?index+(int64_t)l->len:index;
  if(i<0)i=0;
  if((uint64_t)i>l->len)i=(int64_t)l->len;
  swpl_list_push(list,0);
  if(swpl_exception_pending())return;
  memmove(l->items+(size_t)i+1,l->items+(size_t)i,(l->len-1-(size_t)i)*sizeof(int64_t));
  l->items[i]=value;
}
int64_t swpl_list_remove_raw(void *list,int64_t value,int64_t mode){
  SwplNativeList *l=swpl_list_arg(list,"remove() expects a list");if(!l)return 0;
  for(size_t i=0;i<l->len;i++){
    if(swpl_list_item_equal(l->items[i],value,mode)){
      memmove(l->items+i,l->items+i+1,(l->len-i-1)*sizeof(int64_t));l->len--;return 0;
    }
  }
  swpl_exception_raise_named("ValueError","list.remove(x): x not in list");return 0;
}
int64_t swpl_list_index_raw(void *list,int64_t value,int64_t mode,int64_t start,int64_t stop){
  SwplNativeList *l=swpl_list_arg(list,"index() expects a list");if(!l)return -1;
  int64_t s=start<0?start+(int64_t)l->len:start,e=stop<0?stop+(int64_t)l->len:(stop==(int64_t)1<<62?(int64_t)l->len:stop);
  if(s<0)s=0;
  if((uint64_t)s>l->len)s=(int64_t)l->len;
  if(e<0)e=0;
  if((uint64_t)e>l->len)e=(int64_t)l->len;
  for(int64_t i=s;i<e;i++)if(swpl_list_item_equal(l->items[i],value,mode))return i;
  swpl_exception_raise_named("ValueError","value is not in list");return -1;
}
int64_t swpl_list_count_raw(void *list,int64_t value,int64_t mode){
  SwplNativeList *l=swpl_list_arg(list,"count() expects a list");if(!l)return 0;
  int64_t n=0;for(size_t i=0;i<l->len;i++)if(swpl_list_item_equal(l->items[i],value,mode))n++;
  return n;
}
void swpl_list_clear_raw(void *list){
  SwplNativeList *l=swpl_list_arg(list,"clear() expects a list");if(!l)return;
  l->len=0;
}
void swpl_list_reverse_inplace(void *list){
  SwplNativeList *l=swpl_list_arg(list,"reverse() expects a list");if(!l)return;
  for(size_t i=0;i<l->len/2;i++){int64_t t=l->items[i];l->items[i]=l->items[l->len-1-i];l->items[l->len-1-i]=t;}
}
void swpl_list_sort_inplace(void *list,int64_t mode,int64_t reverse){
  SwplNativeList *l=swpl_list_arg(list,"sort() expects a list");if(!l)return;
  void *sorted=swpl_list_sorted_mode(list,(int)mode);if(!sorted)return;
  SwplNativeList *s=swpl_find_native_list(sorted);if(!s||s->len!=l->len)return;
  memcpy(l->items,s->items,l->len*sizeof(int64_t));
  if(reverse)swpl_list_reverse_inplace(list);
}
/* ---- collected list copy without freeing the sorted temp (registered lists are GC-managed) ---- */
/* ---- str.format() ---- */
typedef struct SwplFmtArgs { SwplNativeList *args; SwplNativeList *kwargs; } SwplFmtArgs;
static int64_t swpl_fmt_coerce(int64_t raw){
  if(swpl_find_any_value((const void*)(uintptr_t)(uint64_t)raw))return raw;
  if(raw>0&&swpl_string_lookup(raw))return swpl_any_box(SWPL_ANY_STR,raw);
  return swpl_any_box(SWPL_ANY_INT,raw);
}
static int64_t swpl_format_apply(int64_t value,int64_t conv,const char *spec,size_t speclen){
  int64_t spec_id=swpl_store_slice(spec,speclen);
  if(spec_id<0)return -1;
  if(conv=='r')return swpl_format_str_id(swpl_repr_any(value),spec_id);
  if(conv=='a')return swpl_format_str_id(swpl_ascii_any(value),spec_id);
  if(conv=='s')return swpl_format_str_id(swpl_any_to_py_str_id(value),spec_id);
  return swpl_format_any(value,spec_id);
}
static int64_t swpl_format_str_inner(const char *fmt,SwplFmtArgs *fa,int *auto_mode,int *auto_next,int depth){
  SwplStrBuf out;memset(&out,0,sizeof(out));
  size_t len=strlen(fmt),i=0;
  while(i<len){
    char c=fmt[i];
    if(c=='{'&&i+1<len&&fmt[i+1]=='{'){if(!swpl_sb_putc(&out,'{'))goto fail;i+=2;continue;}
    if(c=='}'&&i+1<len&&fmt[i+1]=='}'){if(!swpl_sb_putc(&out,'}'))goto fail;i+=2;continue;}
    if(c=='}'){swpl_exception_raise_named("ValueError","Single '}' encountered in format string");goto fail2;}
    if(c!='{'){if(!swpl_sb_putc(&out,c))goto fail;i++;continue;}
    /* replacement field */
    size_t field_start=i+1,depth_brace=1,j=field_start;
    while(j<len){
      if(fmt[j]=='{')depth_brace++;
      else if(fmt[j]=='}'){depth_brace--;if(depth_brace==0)break;}
      j++;
    }
    if(j>=len){swpl_exception_raise_named("ValueError","Single '{' encountered in format string");goto fail2;}
    size_t p=field_start;
    size_t name_b=p;
    while(p<j&&fmt[p]!='!'&&fmt[p]!=':'&&fmt[p]!='.'&&fmt[p]!='[')p++;
    size_t name_e=p;
    int64_t value=-1;
    int is_number=1;
    if(name_e==name_b)is_number=0;
    for(size_t k=name_b;k<name_e;k++)if(fmt[k]<'0'||fmt[k]>'9')is_number=0;
    char namebuf[128];
    if(name_e-name_b>=sizeof(namebuf)){swpl_exception_raise_named("ValueError","field name too long");goto fail2;}
    memcpy(namebuf,fmt+name_b,name_e-name_b);namebuf[name_e-name_b]='\0';
    if(name_e==name_b){
      if(*auto_mode==1){swpl_exception_raise_named("ValueError","cannot switch from manual field specification to automatic field numbering");goto fail2;}
      *auto_mode=0;
      int64_t idx=(*auto_next)++;
      if(!fa->args||(uint64_t)idx>=fa->args->len){
        char msg[96];snprintf(msg,sizeof(msg),"Replacement index %" PRId64 " out of range for positional args tuple",idx);
        swpl_exception_raise_named("IndexError",msg);goto fail2;
      }
      value=fa->args->items[idx];
    }else if(is_number){
      if(*auto_mode==0){swpl_exception_raise_named("ValueError","cannot switch from automatic field numbering to manual field specification");goto fail2;}
      *auto_mode=1;
      int64_t idx=strtoll(namebuf,NULL,10);
      if(!fa->args||idx<0||(uint64_t)idx>=fa->args->len){
        char msg[96];snprintf(msg,sizeof(msg),"Replacement index %" PRId64 " out of range for positional args tuple",idx);
        swpl_exception_raise_named("IndexError",msg);goto fail2;
      }
      value=fa->args->items[idx];
    }else{
      int found=0;
      if(fa->kwargs){
        for(size_t k=0;k+1<fa->kwargs->len;k+=2){
          const char *kn=swpl_string_lookup(fa->kwargs->items[k]);
          if(kn&&strcmp(kn,namebuf)==0){value=fa->kwargs->items[k+1];found=1;break;}
        }
      }
      if(!found){
        char msg[160];snprintf(msg,sizeof(msg),"'%s'",namebuf);
        swpl_exception_raise_named("KeyError",msg);goto fail2;
      }
    }
    if(!swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value))value=swpl_fmt_coerce(value);
    /* suffixes */
    while(p<j&&(fmt[p]=='.'||fmt[p]=='[')){
      if(fmt[p]=='.'){
        p++;
        size_t as=p;while(p<j&&(isalnum((unsigned char)fmt[p])||fmt[p]=='_'))p++;
        char abuf[128];size_t an=p-as;
        if(an>=sizeof(abuf))an=sizeof(abuf)-1;
        memcpy(abuf,fmt+as,an);abuf[an]='\0';
        char msg[192];snprintf(msg,sizeof(msg),"object has no attribute '%s'",abuf);
        swpl_exception_raise_named("AttributeError",msg);goto fail2;
      }else{
        p++;
        size_t ks=p;while(p<j&&fmt[p]!=']')p++;
        if(p>=j){swpl_exception_raise_named("ValueError","Expected ']' in format string");goto fail2;}
        size_t ke=p;p++;
        int allnum=ke>ks;
        for(size_t k=ks;k<ke;k++)if(!(fmt[k]>='0'&&fmt[k]<='9')&&!(k==ks&&fmt[k]=='-'))allnum=0;
        SwplAnyValue *av=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value);
        if(allnum){
          char kbuf[64];size_t kn=ke-ks;if(kn>=sizeof(kbuf))kn=sizeof(kbuf)-1;
          memcpy(kbuf,fmt+ks,kn);kbuf[kn]='\0';
          int64_t idx=strtoll(kbuf,NULL,10);
          if(av&&av->tag==SWPL_ANY_LIST){
            SwplNativeList *l=swpl_find_native_list((const void*)(uintptr_t)(uint64_t)av->payload);
            int64_t n=l?(int64_t)l->len:0,ii=idx<0?idx+n:idx;
            if(!l||ii<0||ii>=n){swpl_exception_raise_named("IndexError","list index out of range");goto fail2;}
            value=l->items[ii];
          }else if(av&&av->tag==SWPL_ANY_STR){
            int64_t cid=swpl_str_index_id(av->payload,idx);
            if(cid<0){if(!swpl_exception_pending())swpl_exception_raise_named("IndexError","string index out of range");goto fail2;}
            value=swpl_any_box(SWPL_ANY_STR,cid);
          }else{swpl_exception_raise_named("TypeError","value is not subscriptable");goto fail2;}
        }else{
          char kbuf[256];size_t kn=ke-ks;if(kn>=sizeof(kbuf))kn=sizeof(kbuf)-1;
          memcpy(kbuf,fmt+ks,kn);kbuf[kn]='\0';
          if(av&&av->tag==SWPL_ANY_MAP){
            SwplNativeMap *m=swpl_find_native_map((const void*)(uintptr_t)(uint64_t)av->payload);
            int64_t kid=swpl_store_slice(kbuf,kn);
            if(!m||kid<0){swpl_exception_raise_named("KeyError",kbuf);goto fail2;}
            int64_t raw=swpl_map_get_str(m,kid);
            if(swpl_exception_pending())goto fail2;
            value=raw;
          }else{swpl_exception_raise_named("TypeError","value is not subscriptable");goto fail2;}
        }
        if(!swpl_find_any_value((const void*)(uintptr_t)(uint64_t)value))value=swpl_fmt_coerce(value);
      }
    }
    int64_t conv=0;
    if(p<j&&fmt[p]=='!'){
      p++;
      if(p>=j||(fmt[p]!='r'&&fmt[p]!='s'&&fmt[p]!='a')){swpl_exception_raise_named("ValueError","Unknown conversion specifier");goto fail2;}
      conv=fmt[p];p++;
    }
    const char *spec=fmt+j;size_t speclen=0;
    if(p<j&&fmt[p]==':'){spec=fmt+p+1;speclen=j-(p+1);}
    if(depth<2&&speclen&&memchr(spec,'{',speclen)){
      char *sub=(char*)malloc(speclen+1);if(!sub){swpl_exception_raise_named("MemoryError","unable to allocate string");goto fail2;}
      memcpy(sub,spec,speclen);sub[speclen]='\0';
      int64_t sub_id=swpl_format_str_inner(sub,fa,auto_mode,auto_next,depth+1);
      free(sub);
      if(sub_id<0)goto fail2;
      const char *ss=swpl_string_lookup(sub_id);
      if(!ss)goto fail2;
      spec=ss;speclen=strlen(ss);
      int64_t rid=swpl_format_apply(value,conv,spec,speclen);
      if(rid<0)goto fail2;
      const char *rs=swpl_string_lookup(rid);
      if(!rs||!swpl_sb_puts(&out,rs))goto fail;
    }else{
      int64_t rid=swpl_format_apply(value,conv,spec,speclen);
      if(rid<0)goto fail2;
      const char *rs=swpl_string_lookup(rid);
      if(!rs||!swpl_sb_puts(&out,rs))goto fail;
    }
    i=j+1;
  }
  return swpl_sb_store(&out);
fail:
  free(out.buf);
  if(!swpl_exception_pending())swpl_exception_raise_named("MemoryError","unable to build formatted string");
  return -1;
fail2:
  free(out.buf);
  return -1;
}
int64_t swpl_str_format_any_list(int64_t fmt_id,void *args_value,void *kwargs_value){
  const char *fmt=swpl_string_lookup(fmt_id);
  if(!fmt){swpl_exception_raise_named("TypeError","format() expects a string");return -1;}
  SwplFmtArgs fa;
  fa.args=args_value?swpl_find_native_list(args_value):NULL;
  fa.kwargs=kwargs_value?swpl_find_native_list(kwargs_value):NULL;
  int auto_mode=-1,auto_next=0;
  return swpl_format_str_inner(fmt,&fa,&auto_mode,&auto_next,0);
}
int64_t swpl_str_format_map_id(int64_t fmt_id,void *map,int64_t value_mode){
  const char *fmt=swpl_string_lookup(fmt_id);
  SwplNativeMap*m=swpl_find_native_map(map)?(SwplNativeMap*)map:NULL;
  if(!fmt||!m){swpl_exception_raise_named("TypeError","format_map expects a string and a mapping");return -1;}
  void*kw_list=swpl_list_new();if(!kw_list)return -1;
  for(size_t i=0;i<m->cap;i++){
    if(!m->entries[i].used)continue;
    swpl_list_push(kw_list,m->entries[i].key);
    if(swpl_exception_pending())return -1;
    swpl_list_push(kw_list,swpl_box_elem(m->entries[i].value,(int)value_mode));
    if(swpl_exception_pending())return -1;
  }
  SwplFmtArgs fa;fa.args=NULL;fa.kwargs=swpl_find_native_list(kw_list);
  int auto_mode=-1,auto_next=0;
  return swpl_format_str_inner(fmt,&fa,&auto_mode,&auto_next,0);
}
/* ---- %-formatting ---- */
typedef struct SwplPfVal { int kind; int64_t i; double d; int64_t s; int64_t any; } SwplPfVal;
static SwplPfVal swpl_pf_from_any(int64_t any){
  SwplPfVal v;memset(&v,0,sizeof(v));v.kind=4;v.any=any;v.i=0;v.d=0;v.s=0;
  SwplAnyValue *av=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)any);
  if(av){
    if(av->tag==SWPL_ANY_INT||av->tag==SWPL_ANY_BOOL){v.i=av->payload;v.d=(double)av->payload;}
    else if(av->tag==SWPL_ANY_FLOAT)memcpy(&v.d,&av->payload,8);
    else if(av->tag==SWPL_ANY_STR)v.s=av->payload;
  }
  return v;
}
static int64_t swpl_pf_to_str(SwplPfVal *v,int64_t conv){
  if(v->kind==4){
    if(conv=='r')return swpl_repr_any(v->any);
    if(conv=='a')return swpl_ascii_any(v->any);
    return swpl_any_to_py_str_id(v->any);
  }
  if(v->kind==2){
    if(conv=='r')return swpl_repr_str_id(v->s,0);
    if(conv=='a')return swpl_repr_str_id(v->s,1);
    return v->s;
  }
  if(v->kind==1)return swpl_float_to_str_id(v->d);
  return swpl_int_to_str_id(v->i);
}
static int swpl_pf_to_int(SwplPfVal *v,int64_t *out){
  if(v->kind==0||v->kind==3){*out=v->i;return 1;}
  if(v->kind==1){*out=(int64_t)v->d;return 1;}
  SwplAnyValue *av=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)v->any);
  if(av&&av->tag==SWPL_ANY_INT){*out=av->payload;return 1;}
  if(av&&av->tag==SWPL_ANY_BOOL){*out=av->payload;return 1;}
  if(av&&av->tag==SWPL_ANY_FLOAT){double d;memcpy(&d,&av->payload,8);*out=(int64_t)d;return 1;}
  return 0;
}
static int swpl_pf_to_float(SwplPfVal *v,double *out){
  if(v->kind==1){*out=v->d;return 1;}
  if(v->kind==0||v->kind==3){*out=(double)v->i;return 1;}
  SwplAnyValue *av=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)v->any);
  if(!av)return 0;
  if(av->tag==SWPL_ANY_INT||av->tag==SWPL_ANY_BOOL){*out=(double)av->payload;return 1;}
  if(av->tag==SWPL_ANY_FLOAT){memcpy(out,&av->payload,8);return 1;}
  return 0;
}
static int swpl_pf_fetch(SwplNativeList *list,int64_t mode,int64_t *argi,SwplPfVal *val){
  if(!list||(uint64_t)*argi>=list->len)return 0;
  int64_t item=list->items[(*argi)++];
  if(mode==0)*val=swpl_pf_from_any(item);
  else if(mode==1){val->kind=0;val->i=item;}
  else if(mode==2){val->kind=1;memcpy(&val->d,&item,8);}
  else{val->kind=2;val->s=item;}
  return 1;
}
static int64_t swpl_percent_format_core(int64_t fmt_id,void *container,int64_t mode,int64_t single_any){
  const char *fmt=swpl_string_lookup(fmt_id);
  if(!fmt){swpl_exception_raise_named("TypeError","%-format expects a string");return -1;}
  SwplNativeList *list=NULL;SwplNativeMap *map=NULL;
  if(mode==0||mode==1||mode==2||mode==3)list=container?swpl_find_native_list(container):NULL;
  else if(mode==5)map=swpl_find_native_map(container);
  SwplStrBuf out;memset(&out,0,sizeof(out));
  size_t len=strlen(fmt),i=0;
  int64_t argi=0;int used_single=0;
  while(i<len){
    if(fmt[i]!='%'){if(!swpl_sb_putc(&out,fmt[i]))goto fail;i++;continue;}
    i++;
    if(i>=len){swpl_exception_raise_named("ValueError","incomplete format");goto fail2;}
    char keybuf[256];int has_key=0;
    if(fmt[i]=='('){
      size_t ks=++i;while(i<len&&fmt[i]!=')')i++;
      if(i>=len){swpl_exception_raise_named("ValueError","incomplete format key");goto fail2;}
      size_t kn=i-ks;if(kn>=sizeof(keybuf))kn=sizeof(keybuf)-1;
      memcpy(keybuf,fmt+ks,kn);keybuf[kn]='\0';has_key=1;i++;
    }
    int left=0,plus=0,space=0,alt=0,zero=0;
    while(i<len&&(fmt[i]=='-'||fmt[i]=='+'||fmt[i]==' '||fmt[i]=='#'||fmt[i]=='0')){
      if(fmt[i]=='-')left=1;else if(fmt[i]=='+')plus=1;else if(fmt[i]==' ')space=1;else if(fmt[i]=='#')alt=1;else zero=1;
      i++;
    }
    int64_t width=-1,prec=-1;int width_star=0,prec_star=0;
    if(i<len&&fmt[i]=='*'){width_star=1;i++;}
    else{while(i<len&&isdigit((unsigned char)fmt[i])){if(width<0)width=0;width=width*10+(fmt[i]-'0');i++;}}
    if(i<len&&fmt[i]=='.'){
      i++;prec=0;
      if(i<len&&fmt[i]=='*'){prec_star=1;prec=-2;i++;}
      else while(i<len&&isdigit((unsigned char)fmt[i])){if(prec<0||prec==-2)prec=0;prec=prec*10+(fmt[i]-'0');i++;}
    }
    while(i<len&&(fmt[i]=='h'||fmt[i]=='l'||fmt[i]=='L'))i++;
    if(i>=len){swpl_exception_raise_named("ValueError","incomplete format");goto fail2;}
    char conv=fmt[i];size_t conv_index=i;i++;
    if(conv=='%'){
      if(width>0){int64_t pad=width-1;while(pad-->0)if(!swpl_sb_putc(&out,left?' ':' ')){goto fail;}}
      if(left&&width>0){/* trailing pad handled below via rebuild */}
      if(!swpl_sb_putc(&out,'%'))goto fail;
      if(left&&width>1){int64_t pad=width-1;while(pad-->0)if(!swpl_sb_putc(&out,' '))goto fail;}
      continue;
    }
    /* '*' width/precision consume integer arguments first */
    if(width_star||prec_star){
      if(mode==6){width=0;prec=prec_star?-1:prec;}
      else if(mode==0||mode==1||mode==2||mode==3){
        SwplPfVal wv;memset(&wv,0,sizeof(wv));
        if(width_star){
          if(!swpl_pf_fetch(list,mode,&argi,&wv)){swpl_exception_raise_named("TypeError","not enough arguments for format string");goto fail2;}
          int64_t w;if(!swpl_pf_to_int(&wv,&w)){swpl_exception_raise_named("TypeError","* wants int");goto fail2;}
          width=w<0?0:w;
        }
        if(prec_star){
          memset(&wv,0,sizeof(wv));
          if(!swpl_pf_fetch(list,mode,&argi,&wv)){swpl_exception_raise_named("TypeError","not enough arguments for format string");goto fail2;}
          int64_t w;if(!swpl_pf_to_int(&wv,&w)){swpl_exception_raise_named("TypeError","* wants int");goto fail2;}
          prec=w<0?-1:w;
        }
      }
    }
    /* fetch value */
    SwplPfVal val;memset(&val,0,sizeof(val));
    if(has_key){
      int64_t raw=0;int found=0;
      int64_t kid=swpl_store_slice(keybuf,strlen(keybuf));
      if(mode==5&&map&&kid>=0){raw=swpl_map_get_str(map,kid);if(!swpl_exception_pending())found=1;else swpl_exception_clear();}
      else if(mode==6&&map&&kid>=0){raw=swpl_map_get_str(map,kid);if(!swpl_exception_pending())found=1;else swpl_exception_clear();}
      else{SwplAnyValue *av=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)single_any);
        if(av&&av->tag==SWPL_ANY_MAP&&kid>=0){SwplNativeMap *m=swpl_find_native_map((const void*)(uintptr_t)(uint64_t)av->payload);if(m){raw=swpl_map_get_str(m,kid);if(!swpl_exception_pending())found=1;else swpl_exception_clear();}}}
      if(!found){char msg[300];snprintf(msg,sizeof(msg),"'%s'",keybuf);swpl_exception_raise_named("KeyError",msg);goto fail2;}
      val=swpl_pf_from_any(swpl_fmt_coerce(raw));
    }else if(mode==6){
      if(used_single){swpl_exception_raise_named("TypeError","not enough arguments for format string");goto fail2;}
      used_single=1;val=swpl_pf_from_any(single_any);
    }else if(mode==5){
      swpl_exception_raise_named("TypeError","format requires a mapping");goto fail2;
    }else{
      if(!swpl_pf_fetch(list,mode,&argi,&val)){swpl_exception_raise_named("TypeError","not enough arguments for format string");goto fail2;}
    }
    /* build mini-language spec */
    char spec[80];size_t sp=0;
    if(left)spec[sp++]='<';
    else if(zero&&(conv=='d'||conv=='i'||conv=='u'||conv=='f'||conv=='F'||conv=='e'||conv=='E'||conv=='g'||conv=='G'||conv=='x'||conv=='X'||conv=='o'))spec[sp++]='0';
    if(plus)spec[sp++]='+';else if(space)spec[sp++]=' ';
    if(alt)spec[sp++]='#';
    if(width>0)sp+=(size_t)snprintf(spec+sp,sizeof(spec)-sp,"%" PRId64,width);
    if(prec>=0)sp+=(size_t)snprintf(spec+sp,sizeof(spec)-sp,".%" PRId64,prec);
    int64_t rid=-1;
    if(conv=='s'||conv=='r'||conv=='a'){
      spec[sp++]='s';spec[sp]='\0';
      int64_t sid=swpl_pf_to_str(&val,conv);
      if(sid<0)goto fail2;
      int64_t spec_id=swpl_store_slice(spec,strlen(spec));if(spec_id<0)goto fail2;
      rid=swpl_format_str_id(sid,spec_id);
    }else if(conv=='d'||conv=='i'||conv=='u'||conv=='x'||conv=='X'||conv=='o'){
      int64_t iv;if(!swpl_pf_to_int(&val,&iv)){swpl_exception_raise_named("TypeError","%d format: a real number is required, not a string");goto fail2;}
      spec[sp++]=conv=='u'?'d':conv;spec[sp]='\0';
      int64_t spec_id=swpl_store_slice(spec,strlen(spec));if(spec_id<0)goto fail2;
      rid=swpl_format_i64(iv,spec_id);
    }else if(conv=='c'){
      int64_t iv;if(!swpl_pf_to_int(&val,&iv)){swpl_exception_raise_named("TypeError","%c requires int or char");goto fail2;}
      spec[sp++]='s';spec[sp]='\0';
      int64_t sid=swpl_chr_id(iv);if(sid<0)goto fail2;
      int64_t spec_id=swpl_store_slice(spec,strlen(spec));if(spec_id<0)goto fail2;
      rid=swpl_format_str_id(sid,spec_id);
    }else if(conv=='f'||conv=='F'||conv=='e'||conv=='E'||conv=='g'||conv=='G'){
      double dv;if(!swpl_pf_to_float(&val,&dv)){swpl_exception_raise_named("TypeError","must be real number, not str");goto fail2;}
      spec[sp++]=conv;spec[sp]='\0';
      int64_t spec_id=swpl_store_slice(spec,strlen(spec));if(spec_id<0)goto fail2;
      rid=swpl_format_f64(dv,spec_id);
    }else{
      char msg[128];snprintf(msg,sizeof(msg),"unsupported format character '%c' (0x%02x) at index %zu",conv,(unsigned char)conv,conv_index);
      swpl_exception_raise_named("ValueError",msg);goto fail2;
    }
    if(rid<0||swpl_exception_pending())goto fail2;
    const char *rs=swpl_string_lookup(rid);
    if(!rs||!swpl_sb_puts(&out,rs))goto fail;
  }
  if(mode==6){
    if(!used_single&&len>0&&(strchr(fmt,'%')!=NULL)){}
    else if(!used_single){swpl_exception_raise_named("TypeError","not all arguments converted during string formatting");goto fail2;}
  }else if(list){
    if((uint64_t)argi<list->len){swpl_exception_raise_named("TypeError","not all arguments converted during string formatting");goto fail2;}
  }
  return swpl_sb_store(&out);
fail:
  free(out.buf);
  if(!swpl_exception_pending())swpl_exception_raise_named("MemoryError","unable to build formatted string");
  return -1;
fail2:
  free(out.buf);
  return -1;
}
int64_t swpl_percent_format_list(int64_t fmt_id,void *container,int64_t mode){
  return swpl_percent_format_core(fmt_id,container,mode,0);
}
int64_t swpl_percent_format_any(int64_t fmt_id,int64_t value){
  return swpl_percent_format_core(fmt_id,NULL,6,value);
}
/* ---- Batch A: conversions, input prompt, time, listdir, random, base64, math ---- */
static int64_t swpl_store_cstr_len(const char *s,size_t n){
  return swpl_string_store_borrowed_len(s,n);
}
static int64_t swpl_store_cstr(const char *s){return swpl_store_cstr_len(s,strlen(s));}
int64_t swpl_int_to_str_id(int64_t value){
  /* Manual conversion (snprintf measured ~0.5us/call here). Two
   * digits per division via a pair table, and the length is threaded
   * into the intern store instead of rescanning for hash/length. */
  static const char pairs[]="00010203040506070809""10111213141516171819""20212223242526272829""30313233343536373839""40414243444546474849""50515253545556575859""60616263646566676869""70717273747576777879""80818283848586878889""90919293949596979899";
  char rev[20];int n=0;
  uint64_t mag=value<0?(uint64_t)(-(value+1))+1:(uint64_t)value;
  while(mag>=100){uint64_t q=mag/100;unsigned r=(unsigned)(mag-q*100);rev[n++]=pairs[2*r+1];rev[n++]=pairs[2*r];mag=q;}
  if(mag>=10){rev[n++]=pairs[2*(unsigned)mag+1];rev[n++]=pairs[2*(unsigned)mag];}
  else rev[n++]=(char)('0'+(int)mag);
  char buf[24];char *p=buf;if(value<0)*p++='-';
  while(n>0)*p++=rev[--n];
  return swpl_store_cstr_len(buf,(size_t)(p-buf));
}
int64_t swpl_float_to_str_id(double value){
  /* CPython repr(float) (== str(float)): the shortest decimal that
   * round-trips through strtod, rendered with CPython's notation
   * rules (fixed for decimal-point position -4..16, scientific
   * otherwise, always a '.' or exponent marker, >=2 exponent digits).
   * The previous "%.15g" (+".0") was observably wrong: 2.0 -> "2",
   * 1/3 -> 15 digits, 0.1+0.2 -> "0.3". Shortest-digit search: try
   * %.0e .. %.16e (1..17 significant digits); the first that parses
   * back to the identical double gives CPython's digit string. */
  if(isnan(value))return swpl_store_cstr("nan");
  if(isinf(value))return swpl_store_cstr(value<0?"-inf":"inf");
  if(value==0.0)return swpl_store_cstr(signbit(value)?"-0.0":"0.0");
  char buf[64];int prec=16;
  for(int p=0;p<=16;p++){
    snprintf(buf,sizeof(buf),"%.*e",p,value);
    if(strtod(buf,NULL)==value){prec=p;break;}
  }
  snprintf(buf,sizeof(buf),"%.*e",prec,value);
  /* buf is [-]d[.ddd]e±XX: extract sign, digit string, exponent. */
  const char *p=buf;int negative=0;
  if(*p=='-'){negative=1;p++;}else if(*p=='+')p++;
  char digits[24];int ndigits=0;
  while(*p&&*p!='e'&&*p!='E'){if(*p!='.')digits[ndigits++]=*p;p++;}
  digits[ndigits]='\0';
  while(ndigits>1&&digits[ndigits-1]=='0')digits[--ndigits]='\0';
  int exp10=(int)strtol(p+1,NULL,10);
  int point=exp10+1; /* digits before the decimal point in fixed form */
  char out[80];size_t o=0;
  if(negative)out[o++]='-';
  if(point>=-3&&point<=16){ /* -4 <= exp10 < 16, as in CPython */
    /* fixed notation */
    if(point<=0){
      out[o++]='0';out[o++]='.';
      for(int i=0;i<-point;i++)out[o++]='0';
      memcpy(out+o,digits,(size_t)ndigits);o+=(size_t)ndigits;
    }else if(point>=ndigits){
      memcpy(out+o,digits,(size_t)ndigits);o+=(size_t)ndigits;
      for(int i=ndigits;i<point;i++)out[o++]='0';
      out[o++]='.';out[o++]='0';
    }else{
      memcpy(out+o,digits,(size_t)point);o+=(size_t)point;
      out[o++]='.';
      memcpy(out+o,digits+point,(size_t)(ndigits-point));o+=(size_t)(ndigits-point);
    }
  }else{
    out[o++]=digits[0];
    if(ndigits>1){out[o++]='.';memcpy(out+o,digits+1,(size_t)(ndigits-1));o+=(size_t)(ndigits-1);}
    o+=(size_t)snprintf(out+o,sizeof(out)-o,"e%c%02d",exp10<0?'-':'+',exp10<0?-exp10:exp10);
  }
  out[o]='\0';
  return swpl_store_cstr_len(out,o);
}
static int swpl_py_space(unsigned char c){
  return c==' '||(c>=0x09&&c<=0x0d)||c==0x1c||c==0x1d||c==0x1e||c==0x1f;
}
static int swpl_digit_value(unsigned char c){
  if(c>='0'&&c<='9')return c-'0';
  if(c>='a'&&c<='z')return c-'a'+10;
  if(c>='A'&&c<='Z')return c-'A'+10;
  return -1;
}
static void swpl_raise_invalid_int(int64_t text_id,int64_t base){
  int64_t rid=swpl_repr_str_id(text_id,0);
  const char *r=rid>=0?swpl_string_lookup(rid):"''";
  char prefix[80];
  snprintf(prefix,sizeof(prefix),"invalid literal for int() with base %" PRId64 ": ",base);
  size_t need=strlen(prefix)+strlen(r)+1;
  char *msg=(char*)malloc(need);
  if(msg){snprintf(msg,need,"%s%s",prefix,r);swpl_exception_raise_named("ValueError",msg);free(msg);}
  else swpl_exception_raise_named("ValueError","invalid literal for int()");
}
/* Python int(text, base) semantics (ASCII digits; unicode Nd digits are a
 * documented SWPL limitation). base==10 is the legacy swpl_str_to_int_id. */
static int64_t swpl_parse_int_text(int64_t text_id,int64_t base){
  const unsigned char *text=(const unsigned char*)swpl_string_lookup(text_id);
  if(!text){swpl_exception_raise_named("ValueError","int() expects a valid string");return 0;}
  if(base!=0&&(base<2||base>36)){
    swpl_exception_raise_named("ValueError","int() base must be >= 2 and <= 36, or 0");
    return 0;
  }
  size_t len=strlen((const char*)text);
  size_t lo=0,hi=len;
  while(lo<hi&&swpl_py_space(text[lo]))lo++;
  while(hi>lo&&swpl_py_space(text[hi-1]))hi--;
  if(lo==hi){swpl_raise_invalid_int(text_id,base);return 0;}
  size_t p=lo;
  int negative=0;
  if(text[p]=='+'||text[p]=='-'){negative=text[p]=='-';p++;}
  if(p>=hi){swpl_raise_invalid_int(text_id,base);return 0;}
  int64_t eff_base=base;
  int had_prefix=0;
  /* Optional base prefix: for base==0 a 0x/0o/0b prefix selects the base;
   * for an explicit matching base the same prefix may be present. */
  if(p+1<hi&&text[p]=='0'){
    unsigned char c1=text[p+1];
    int64_t pb=0;
    if(c1=='x'||c1=='X')pb=16;
    else if(c1=='o'||c1=='O')pb=8;
    else if(c1=='b'||c1=='B')pb=2;
    if(pb&&(base==0||base==pb)){eff_base=pb;had_prefix=1;p+=2;}
  }
  if(eff_base==0)eff_base=10;
  if(p>=hi){swpl_raise_invalid_int(text_id,base);return 0;}
  /* A single underscore may sit between the base prefix and the first digit. */
  if(had_prefix&&text[p]=='_'){
    if(p+1>=hi||swpl_digit_value(text[p+1])<0||swpl_digit_value(text[p+1])>=(int)eff_base){
      swpl_raise_invalid_int(text_id,base);return 0;
    }
    p++;
  }
  uint64_t acc=0;
  int overflow=0,any_digit=0,any_nonzero=0,first_digit=-1,digit_count=0;
  uint64_t limit=negative?(uint64_t)INT64_MAX+1u:(uint64_t)INT64_MAX;
  /* prior char kind for underscore validation: 0=start/prefix,1=digit,2=underscore */
  int prev=had_prefix?0:0;
  int last_was_digit=0;
  for(size_t i=p;i<hi;i++){
    unsigned char c=text[i];
    if(c=='_'){
      if(!last_was_digit){swpl_raise_invalid_int(text_id,base);return 0;}
      if(i+1>=hi){swpl_raise_invalid_int(text_id,base);return 0;}
      int nv=swpl_digit_value(text[i+1]);
      if(nv<0||nv>=(int)eff_base){swpl_raise_invalid_int(text_id,base);return 0;}
      last_was_digit=0;prev=2;continue;
    }
    int d=swpl_digit_value(c);
    if(d<0||d>=(int)eff_base){swpl_raise_invalid_int(text_id,base);return 0;}
    if(first_digit<0)first_digit=d;
    digit_count++;
    any_digit=1;last_was_digit=1;prev=1;
    if(d!=0)any_nonzero=1;
    if(!overflow){
      if(acc>((limit-(uint64_t)d)/(uint64_t)eff_base))overflow=1;
      else acc=acc*(uint64_t)eff_base+(uint64_t)d;
    }
  }
  (void)prev;
  if(!any_digit||!last_was_digit){swpl_raise_invalid_int(text_id,base);return 0;}
  /* base==0 decimal with a leading zero: only all-zero literals are valid
   * ("00" ok, "012"/"01" invalid), matching CPython. */
  if(base==0&&!had_prefix&&first_digit==0&&digit_count>1&&any_nonzero){
    swpl_raise_invalid_int(text_id,base);return 0;
  }
  if(overflow){
    swpl_exception_raise_named("OverflowError","int value too large to convert");
    return 0;
  }
  if(negative){
    if(acc==(uint64_t)INT64_MAX+1u)return INT64_MIN;
    return -(int64_t)acc;
  }
  return (int64_t)acc;
}
int64_t swpl_str_to_int_id(int64_t text_id){
  return swpl_parse_int_text(text_id,10);
}
int64_t swpl_str_to_int_base_id(int64_t text_id,int64_t base){
  return swpl_parse_int_text(text_id,base);
}
int64_t swpl_any_to_int_base_id(int64_t value,int64_t base){
  if(base!=0&&(base<2||base>36)){
    swpl_exception_raise_named("ValueError","int() base must be >= 2 and <= 36, or 0");
    return 0;
  }
  SwplAnyValue *v=swpl_require_any(value);if(!v)return 0;
  if(v->tag!=SWPL_ANY_STR){
    swpl_exception_raise_named("TypeError","int() can't convert non-string with explicit base");
    return 0;
  }
  return swpl_parse_int_text(v->payload,base);
}
static void swpl_raise_invalid_float(int64_t text_id){
  int64_t rid=swpl_repr_str_id(text_id,0);
  const char *r=rid>=0?swpl_string_lookup(rid):"''";
  const char *prefix="could not convert string to float: ";
  size_t need=strlen(prefix)+strlen(r)+1;
  char *msg=(char*)malloc(need);
  if(msg){snprintf(msg,need,"%s%s",prefix,r);swpl_exception_raise_named("ValueError",msg);free(msg);}
  else swpl_exception_raise_named("ValueError","could not convert string to float");
}
static int swpl_ci_equal(const unsigned char *s,size_t n,const char *word){
  size_t m=strlen(word);
  if(n!=m)return 0;
  for(size_t i=0;i<n;i++){
    unsigned char c=s[i];if(c>='A'&&c<='Z')c=(unsigned char)(c-'A'+'a');
    if(c!=(unsigned char)word[i])return 0;
  }
  return 1;
}
/* Python float(text) semantics for ASCII input: underscores only between
 * digits, inf/infinity/nan spellings, no hex floats. */
double swpl_str_to_float(int64_t text_id){
  const unsigned char *text=(const unsigned char*)swpl_string_lookup(text_id);
  if(!text){swpl_exception_raise_named("ValueError","float() expects a valid string");return 0.0;}
  size_t len=strlen((const char*)text);
  size_t lo=0,hi=len;
  while(lo<hi&&swpl_py_space(text[lo]))lo++;
  while(hi>lo&&swpl_py_space(text[hi-1]))hi--;
  if(lo==hi){swpl_raise_invalid_float(text_id);return 0.0;}
  size_t p=lo;
  int negative=0;
  if(text[p]=='+'||text[p]=='-'){negative=text[p]=='-';p++;}
  if(p>=hi){swpl_raise_invalid_float(text_id);return 0.0;}
  size_t rest=hi-p;
  if(swpl_ci_equal(text+p,rest,"inf")||swpl_ci_equal(text+p,rest,"infinity")){
    return negative?-INFINITY:INFINITY;
  }
  if(swpl_ci_equal(text+p,rest,"nan")){
    double nanv=NAN;return negative?-nanv:nanv;
  }
  /* Validate grammar: digits(_digits)* ('.' digits(_digits)*)? exponent? and
   * collect a cleaned copy without underscores for strtod. */
  char *clean=(char*)malloc(rest+2);
  if(!clean){swpl_exception_raise_named("MemoryError","unable to allocate float text");return 0.0;}
  size_t o=0;
  if(negative)clean[o++]='-';
  int mantissa_digits=0,int_digits=0,frac_digits=0;
  int prev_digit=0;
  size_t i=p;
  /* integer part */
  while(i<hi){
    unsigned char c=text[i];
    if(c>='0'&&c<='9'){clean[o++]=(char)c;mantissa_digits++;int_digits++;prev_digit=1;i++;continue;}
    if(c=='_'){
      if(!prev_digit){free(clean);swpl_raise_invalid_float(text_id);return 0.0;}
      if(i+1>=hi||text[i+1]<'0'||text[i+1]>'9'){free(clean);swpl_raise_invalid_float(text_id);return 0.0;}
      prev_digit=0;i++;continue;
    }
    break;
  }
  /* fraction */
  if(i<hi&&text[i]=='.'){
    clean[o++]='.';
    i++;
    prev_digit=0;
    /* a '.' directly after digits is fine; underscore right after '.' is not */
    while(i<hi){
      unsigned char c=text[i];
      if(c>='0'&&c<='9'){clean[o++]=(char)c;mantissa_digits++;frac_digits++;prev_digit=1;i++;continue;}
      if(c=='_'){
        if(!prev_digit){free(clean);swpl_raise_invalid_float(text_id);return 0.0;}
        if(i+1>=hi||text[i+1]<'0'||text[i+1]>'9'){free(clean);swpl_raise_invalid_float(text_id);return 0.0;}
        prev_digit=0;i++;continue;
      }
      break;
    }
    (void)frac_digits;
  }
  if(mantissa_digits==0){free(clean);swpl_raise_invalid_float(text_id);return 0.0;}
  /* exponent */
  if(i<hi&&(text[i]=='e'||text[i]=='E')){
    clean[o++]='e';
    i++;
    if(i<hi&&(text[i]=='+'||text[i]=='-')){clean[o++]=(char)text[i];i++;}
    int exp_digits=0;prev_digit=0;
    while(i<hi){
      unsigned char c=text[i];
      if(c>='0'&&c<='9'){clean[o++]=(char)c;exp_digits++;prev_digit=1;i++;continue;}
      if(c=='_'){
        if(!prev_digit){free(clean);swpl_raise_invalid_float(text_id);return 0.0;}
        if(i+1>=hi||text[i+1]<'0'||text[i+1]>'9'){free(clean);swpl_raise_invalid_float(text_id);return 0.0;}
        prev_digit=0;i++;continue;
      }
      break;
    }
    if(exp_digits==0){free(clean);swpl_raise_invalid_float(text_id);return 0.0;}
  }
  if(i!=hi){free(clean);swpl_raise_invalid_float(text_id);return 0.0;}
  (void)int_digits;
  clean[o]='\0';
  char *tail=NULL;
  double v=strtod(clean,&tail);
  int ok=(tail&&*tail=='\0'&&tail!=clean);
  free(clean);
  if(!ok){swpl_raise_invalid_float(text_id);return 0.0;}
  return v;
}
int64_t swpl_input_prompt_id(int64_t prompt_id){
  const char *prompt=swpl_string_lookup(prompt_id);
  if(!prompt){swpl_exception_raise_named("ValueError","input prompt must be a valid string");return -1;}
  fputs(prompt,stdout);fflush(stdout);
  char *s=swpl_input_line();
  if(!s)return -1;
  return swpl_string_store_owned(s);
}
double swpl_time_unix_s(void){
#if defined(_WIN32)
  FILETIME ft;ULARGE_INTEGER u;GetSystemTimeAsFileTime(&ft);u.LowPart=ft.dwLowDateTime;u.HighPart=ft.dwHighDateTime;
  return (double)(((long double)u.QuadPart-116444736000000000.0L)/10000000.0L);
#else
  struct timespec ts;
  if(clock_gettime(CLOCK_REALTIME,&ts)!=0){swpl_exception_raise_named("OSError","unable to read wall clock");return 0.0;}
  return (double)ts.tv_sec+(double)ts.tv_nsec/1000000000.0;
#endif
}
double swpl_time_monotonic_s(void){
#if defined(_WIN32)
  LARGE_INTEGER c,f;
  if(!QueryPerformanceCounter(&c)||!QueryPerformanceFrequency(&f)||f.QuadPart<=0){swpl_exception_raise_named("OSError","unable to read monotonic clock");return 0.0;}
  return (double)((long double)c.QuadPart/(long double)f.QuadPart);
#else
  struct timespec ts;
  if(clock_gettime(CLOCK_MONOTONIC,&ts)!=0){swpl_exception_raise_named("OSError","unable to read monotonic clock");return 0.0;}
  return (double)ts.tv_sec+(double)ts.tv_nsec/1000000000.0;
#endif
}
static void *swpl_time_parts_impl(int64_t epoch_seconds,int utc){
  void *list=swpl_list_new();
  if(!list)return NULL;
  if(epoch_seconds<INT64_C(-62135596800)||epoch_seconds>253402300799LL){
    swpl_exception_raise_named("ValueError","epoch seconds out of supported range");return list;
  }
  time_t t=(time_t)epoch_seconds;
  struct tm tmv;
#if defined(_WIN32)
  int rc=utc?gmtime_s(&tmv,&t):localtime_s(&tmv,&t);
  if(rc!=0){swpl_exception_raise_named("OSError","unable to convert time");return list;}
#else
  struct tm *r=utc?gmtime_r(&t,&tmv):localtime_r(&t,&tmv);
  if(!r){swpl_exception_raise_named("OSError","unable to convert time");return list;}
#endif
  int64_t vals[8];
  vals[0]=(int64_t)tmv.tm_year+1900;vals[1]=(int64_t)tmv.tm_mon+1;vals[2]=tmv.tm_mday;
  vals[3]=tmv.tm_hour;vals[4]=tmv.tm_min;vals[5]=tmv.tm_sec;
  vals[6]=(tmv.tm_wday+6)%7;vals[7]=(int64_t)tmv.tm_yday+1;
  for(int i=0;i<8;i++){swpl_list_push(list,vals[i]);if(swpl_exception_pending())return list;}
  return list;
}
void *swpl_time_local_parts(int64_t epoch_seconds){return swpl_time_parts_impl(epoch_seconds,0);}
void *swpl_time_gmtime_parts(int64_t epoch_seconds){return swpl_time_parts_impl(epoch_seconds,1);}
int64_t swpl_time_mktime(int64_t year,int64_t month,int64_t day,int64_t hour,int64_t minute,int64_t second){
  if(month<1||month>12||day<1||day>31||hour<0||hour>23||minute<0||minute>59||second<0||second>61||year<1970||year>9999){
    swpl_exception_raise_named("ValueError","invalid broken-down time for mktime");return -1;
  }
  struct tm tmv;memset(&tmv,0,sizeof(tmv));
  tmv.tm_year=(int)(year-1900);tmv.tm_mon=(int)(month-1);tmv.tm_mday=(int)day;
  tmv.tm_hour=(int)hour;tmv.tm_min=(int)minute;tmv.tm_sec=(int)second;tmv.tm_isdst=-1;
#if defined(_WIN32)
  __time64_t t=_mktime64(&tmv);
  if(t==( __time64_t)-1){swpl_exception_raise_named("ValueError","invalid broken-down time for mktime");return -1;}
  return (int64_t)t;
#else
  time_t t=mktime(&tmv);
  if(t==(time_t)-1){swpl_exception_raise_named("ValueError","invalid broken-down time for mktime");return -1;}
  return (int64_t)t;
#endif
}
static int64_t swpl_time_store_cstr(const char *s){
  if(!s)s="";
  size_t n=strlen(s);char *copy=(char*)malloc(n+1);if(!copy){swpl_exception_raise_named("MemoryError","unable to allocate string");return -1;}
  memcpy(copy,s,n+1);return swpl_string_store_owned(copy);
}
int64_t swpl_time_local_zone_name(int64_t epoch_seconds){
  time_t t=(time_t)epoch_seconds;struct tm tmv;
#if defined(_WIN32)
  if(localtime_s(&tmv,&t)!=0){swpl_exception_raise_named("OSError","unable to convert time");return -1;}
  const char *name=_tzname[tmv.tm_isdst>0?1:0];
#else
  if(!localtime_r(&t,&tmv)){swpl_exception_raise_named("OSError","unable to convert time");return -1;}
  const char *name=tmv.tm_zone?tmv.tm_zone:(tzname[tmv.tm_isdst>0?1:0]?tzname[tmv.tm_isdst>0?1:0]:"");
#endif
  return swpl_time_store_cstr(name?name:"");
}
int64_t swpl_time_local_gmtoff(int64_t epoch_seconds){
  time_t t=(time_t)epoch_seconds;struct tm tmv;
#if defined(_WIN32)
  if(localtime_s(&tmv,&t)!=0){swpl_exception_raise_named("OSError","unable to convert time");return 0;}
#else
  if(!localtime_r(&t,&tmv)){swpl_exception_raise_named("OSError","unable to convert time");return 0;}
#endif
#if defined(_WIN32) || defined(SWPL_NO_TM_GMTOFF)
  struct tm back=tmv;back.tm_isdst=-1;time_t lt=mktime(&back);
  if(lt==(time_t)-1)return 0;
  return (int64_t)(epoch_seconds-(int64_t)lt);
#else
  return (int64_t)tmv.tm_gmtoff;
#endif
}
int64_t swpl_time_local_isdst(int64_t epoch_seconds){
  time_t t=(time_t)epoch_seconds;struct tm tmv;
#if defined(_WIN32)
  if(localtime_s(&tmv,&t)!=0){swpl_exception_raise_named("OSError","unable to convert time");return -1;}
#else
  if(!localtime_r(&t,&tmv)){swpl_exception_raise_named("OSError","unable to convert time");return -1;}
#endif
  return (int64_t)tmv.tm_isdst;
}
void *swpl_time_tz_names(void){
  void *list=swpl_list_new();if(!list)return NULL;
#if defined(_WIN32)
  _tzset();
#else
  tzset();
#endif
#if defined(_WIN32)
  const char *a=_tzname[0]?_tzname[0]:"";const char *b=_tzname[1]?_tzname[1]:"";
#else
  const char *a=tzname[0]?tzname[0]:"";const char *b=tzname[1]?tzname[1]:"";
#endif
  int64_t ida=swpl_time_store_cstr(a);if(ida>=0)swpl_list_push(list,ida);
  if(!swpl_exception_pending()){int64_t idb=swpl_time_store_cstr(b);if(idb>=0)swpl_list_push(list,idb);}
  return list;
}
int64_t swpl_time_clock_settime_ns(int64_t clock_id,int64_t ns){
#if defined(_WIN32)
  if(clock_id!=0){swpl_exception_raise_named("OSError","clock_settime not supported for this clock");return 0;}
  int64_t sec=ns/INT64_C(1000000000);int64_t rem=ns%INT64_C(1000000000);
  if(rem<0){rem+=INT64_C(1000000000);sec-=1;}
  time_t tt=(time_t)sec;struct tm tmv;
  if(sec<0||gmtime_s(&tmv,&tt)!=0){swpl_exception_raise_named("OSError","clock_settime value out of range");return 0;}
  SYSTEMTIME st;memset(&st,0,sizeof(st));
  st.wYear=(WORD)(tmv.tm_year+1900);st.wMonth=(WORD)(tmv.tm_mon+1);st.wDay=(WORD)tmv.tm_mday;
  st.wHour=(WORD)tmv.tm_hour;st.wMinute=(WORD)tmv.tm_min;st.wSecond=(WORD)tmv.tm_sec;
  st.wMilliseconds=(WORD)(rem/INT64_C(1000000));
  if(!SetSystemTime(&st)){swpl_exception_raise_named("OSError","unable to set system time");return 0;}
  return 1;
#else
  struct timespec ts;ts.tv_sec=(time_t)(ns/INT64_C(1000000000));ts.tv_nsec=(long)(ns%INT64_C(1000000000));
  if(ts.tv_nsec<0){ts.tv_nsec+=1000000000L;ts.tv_sec-=1;}
  if(clock_settime((clockid_t)clock_id,&ts)!=0){swpl_exception_raise_named("OSError","unable to set clock time");return 0;}
  return 1;
#endif
}
int64_t swpl_time_pthread_getcpuclockid(int64_t thread_id){
#if defined(_WIN32)
  (void)thread_id;swpl_exception_raise_named("OSError","pthread_getcpuclockid not supported on this platform");return -1;
#else
  clockid_t cid;
  if(pthread_getcpuclockid((pthread_t)(uintptr_t)thread_id,&cid)!=0){swpl_exception_raise_named("OSError","pthread_getcpuclockid failed");return -1;}
  return (int64_t)cid;
#endif
}
static int swpl_cmp_str(const void *a,const void *b){
  const char * const *x=(const char * const *)a;const char * const *y=(const char * const *)b;
  return strcmp(*x,*y);
}
void *swpl_os_listdir_id(int64_t path_id){
  const char *path=swpl_string_lookup(path_id);
  void *list=swpl_list_new();
  if(!list)return NULL;
  if(!path){swpl_exception_raise_named("ValueError","os_listdir expects a valid string");return list;}
  if(!*path)path=".";
  char **names=NULL;size_t len=0,cap=0;
#if defined(_WIN32)
  char pattern[4096];
  size_t pn=strlen(path);
  if(pn+2>=sizeof(pattern)){swpl_exception_raise_named("OSError","directory path too long");return list;}
  memcpy(pattern,path,pn);
  if(pn&&pattern[pn-1]!='\\'&&pattern[pn-1]!='/')pattern[pn++]='\\';
  pattern[pn++]='*';pattern[pn]='\0';
  WIN32_FIND_DATAA data;HANDLE h=FindFirstFileA(pattern,&data);
  if(h==INVALID_HANDLE_VALUE){swpl_exception_raise_named("OSError","unable to list directory");return list;}
  do{
    const char *name=data.cFileName;
    if(!strcmp(name,".")||!strcmp(name,".."))continue;
    if(len==cap){size_t nc=cap?cap*2:16;char **nn=(char**)realloc(names,nc*sizeof(char*));if(!nn){break;}names=nn;cap=nc;}
    size_t ln=strlen(name);char *copy=(char*)malloc(ln+1);if(!copy)break;memcpy(copy,name,ln+1);names[len++]=copy;
  }while(FindNextFileA(h,&data));
  FindClose(h);
#else
  DIR *d=opendir(path);
  if(!d){swpl_exception_raise_named("OSError","unable to list directory");return list;}
  struct dirent *e;
  while((e=readdir(d))!=NULL){
    if(!strcmp(e->d_name,".")||!strcmp(e->d_name,".."))continue;
    if(len==cap){size_t nc=cap?cap*2:16;char **nn=(char**)realloc(names,nc*sizeof(char*));if(!nn)break;names=nn;cap=nc;}
    size_t ln=strlen(e->d_name);char *copy=(char*)malloc(ln+1);if(!copy)break;memcpy(copy,e->d_name,ln+1);names[len++]=copy;
  }
  closedir(d);
#endif
  if(len>1)qsort(names,len,sizeof(char*),swpl_cmp_str);
  for(size_t i=0;i<len;i++){
    int64_t id=swpl_string_store_owned(names[i]);names[i]=NULL;
    if(id>=0){swpl_list_push(list,id);if(swpl_exception_pending())break;}
  }
  for(size_t i=0;i<len;i++)free(names[i]);
  free(names);
  return list;
}
/* xorshift64* with splitmix seeding */
static uint64_t swpl_random_state;
static int swpl_random_seeded;
static uint64_t swpl_random_next_u64(void){
  if(!swpl_random_seeded){
    uint64_t seed=(uint64_t)swpl_time_unix_ns()^(uint64_t)(uintptr_t)&swpl_random_state*2685821657736338717ULL;
#if !defined(_WIN32)
    seed^=(uint64_t)getpid()*1099511628211ULL;
#endif
    swpl_random_state=seed?seed:88172645463325252ULL;
    /* warm up */
    for(int i=0;i<8;i++){swpl_random_state^=swpl_random_state>>12;swpl_random_state^=swpl_random_state<<25;swpl_random_state^=swpl_random_state>>27;}
    swpl_random_seeded=1;
  }
  uint64_t x=swpl_random_state;
  x^=x>>12;x^=x<<25;x^=x>>27;
  swpl_random_state=x;
  return x*2685821657736338717ULL;
}
void swpl_random_seed(int64_t seed){
  uint64_t z=(uint64_t)seed+0x9e3779b97f4a7c15ULL;
  z=(z^(z>>30))*0xbf58476d1ce4e5b9ULL;
  z=(z^(z>>27))*0x94d049bb133111ebULL;
  z=z^(z>>31);
  swpl_random_state=z?z:88172645463325252ULL;
  swpl_random_seeded=1;
}
int64_t swpl_random_int_range(int64_t low,int64_t high){
  if(low>high){swpl_exception_raise_named("ValueError","random_int_range requires low <= high");return 0;}
  uint64_t span=(uint64_t)high-(uint64_t)low+1;
  if(span==0)return (int64_t)swpl_random_next_u64();
  uint64_t limit=0;
  if(span!=0)limit=UINT64_MAX-(UINT64_MAX%span);
  uint64_t r;
  do{r=swpl_random_next_u64();}while(limit&&r>=limit);
  return (int64_t)((uint64_t)low+(r%span));
}
double swpl_random_float(void){
  uint64_t r=swpl_random_next_u64()>>11;
  return (double)r*(1.0/9007199254740992.0);
}
static const char swpl_b64alpha[]="ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
int64_t swpl_base64_encode(void *data){
  SwplNativeList *bytes=(SwplNativeList*)swpl_find_native_list(data);
  if(!bytes){swpl_exception_raise_named("TypeError","base64_encode expects a byte list");return -1;}
  for(size_t i=0;i<bytes->len;i++)if(bytes->items[i]<0||bytes->items[i]>255){swpl_exception_raise_named("ValueError","byte values must be in 0..255");return -1;}
  if(bytes->len>SIZE_MAX/4*3){swpl_exception_raise_named("OverflowError","byte list too large to encode");return -1;}
  size_t outlen=((bytes->len+2)/3)*4;
  char *out=(char*)malloc(outlen+1);
  if(!out){swpl_exception_raise_named("MemoryError","unable to allocate base64 text");return -1;}
  size_t o=0;
  for(size_t i=0;i<bytes->len;i+=3){
    int rem=(int)(bytes->len-i);
    unsigned int a=(unsigned char)bytes->items[i];
    unsigned int b=rem>1?(unsigned char)bytes->items[i+1]:0;
    unsigned int c=rem>2?(unsigned char)bytes->items[i+2]:0;
    out[o++]=swpl_b64alpha[a>>2];
    out[o++]=swpl_b64alpha[((a&3)<<4)|(b>>4)];
    out[o++]=rem>1?swpl_b64alpha[((b&15)<<2)|(c>>6)]:'=';
    out[o++]=rem>2?swpl_b64alpha[c&63]:'=';
  }
  out[o]='\0';
  return swpl_string_store_owned(out);
}
static int swpl_b64val(char c){
  if(c>='A'&&c<='Z')return c-'A';
  if(c>='a'&&c<='z')return c-'a'+26;
  if(c>='0'&&c<='9')return c-'0'+52;
  if(c=='+')return 62;
  if(c=='/')return 63;
  return -1;
}
void *swpl_base64_decode(int64_t text_id){
  const char *text=swpl_string_lookup(text_id);
  void *list=swpl_list_new();
  if(!list)return NULL;
  if(!text){swpl_exception_raise_named("ValueError","base64_decode expects a valid string");return list;}
  /* strip whitespace */
  size_t n=strlen(text);char *clean=(char*)malloc(n+1);
  if(!clean){swpl_exception_raise_named("MemoryError","unable to allocate base64 text");return list;}
  size_t m=0;
  for(size_t i=0;i<n;i++)if(!isspace((unsigned char)text[i]))clean[m++]=text[i];
  clean[m]='\0';
  if(m%4!=0){free(clean);swpl_exception_raise_named("ValueError","invalid base64 length");return list;}
  size_t pad=0;
  if(m>=1&&clean[m-1]=='=')pad++;
  if(m>=2&&clean[m-2]=='=')pad++;
  for(size_t i=0;i+pad<m;i++)if(swpl_b64val(clean[i])<0){free(clean);swpl_exception_raise_named("ValueError","invalid base64 character");return list;}
  for(size_t i=0;i<m;i+=4){
    int v0=swpl_b64val(clean[i]);int v1=swpl_b64val(clean[i+1]);
    int last=(i+4==m);
    int v2=last&&pad>=2?0:swpl_b64val(clean[i+2]);
    int v3=last&&pad>=1?0:swpl_b64val(clean[i+3]);
    if(v0<0||v1<0||v2<0||v3<0){free(clean);swpl_exception_raise_named("ValueError","invalid base64 character");return list;}
    unsigned int triple=((unsigned int)v0<<18)|((unsigned int)v1<<12)|((unsigned int)v2<<6)|(unsigned int)v3;
    swpl_list_push(list,(int64_t)((triple>>16)&255));
    if(swpl_exception_pending()){free(clean);return list;}
    if(!(last&&pad>=2)){swpl_list_push(list,(int64_t)((triple>>8)&255));if(swpl_exception_pending()){free(clean);return list;}}
    if(!(last&&pad>=1)){swpl_list_push(list,(int64_t)(triple&255));if(swpl_exception_pending()){free(clean);return list;}}
  }
  free(clean);
  return list;
}
/* ------------------------------------------------------------------ */
/* Cryptography foundation (hashlib / hmac / secrets / Fernet), in C.  */
/* Pure portable implementations: no OpenSSL dependency, so behavior  */
/* is identical with or without SWPL_WITH_OPENSSL. Every temporary    */
/* buffer is freed on all paths and key material is wiped before      */
/* release. Randomness fails closed (getrandom / /dev/urandom /       */
/* rand_s) -- never the legacy xorshift generator used for WS masks.  */
/* ------------------------------------------------------------------ */
/* getrandom() is used only on glibc Linux: bionic declares it only for
 * newer Android APIs, so Android falls through to /dev/urandom below. */
#if defined(__linux__) && !defined(__ANDROID__) && !defined(_WIN32)
#include <sys/random.h>
#endif
#if defined(_WIN32)
extern int rand_s(unsigned int *value);
#endif
static void swpl_crypto_wipe(void *ptr,size_t length){
  volatile unsigned char *p=(volatile unsigned char*)ptr;
  while(length>0){*p++=0;length--;}
}
static int swpl_crypto_secure_random(unsigned char *out,size_t count){
  size_t got=0;
#if defined(__linux__) && !defined(__ANDROID__) && !defined(_WIN32)
  while(got<count){
    ssize_t n=getrandom(out+got,count-got,0);
    if(n<0){if(errno==EINTR)continue;break;}
    if(n==0)break;
    got+=(size_t)n;
  }
  if(got==count)return 1;
#elif !defined(_WIN32)
  FILE *urandom=fopen("/dev/urandom","rb");
  if(urandom){
    got=fread(out,1,count,urandom);
    fclose(urandom);
    if(got==count)return 1;
  }
#else
  while(got<count){
    unsigned int v=0;
    if(rand_s(&v)!=0)return 0;
    size_t chunk=sizeof(v)<count-got?sizeof(v):count-got;
    memcpy(out+got,&v,chunk);got+=chunk;
  }
  return 1;
#endif
  return 0;
}
/* Copy a validated byte list into a fresh malloc buffer (caller frees).
 * Raises TypeError/ValueError like the base64 entry points. */
static unsigned char *swpl_crypto_list_bytes(void *data,size_t *length_out,const char *what){
  SwplNativeList *bytes=(SwplNativeList*)swpl_find_native_list(data);
  if(!bytes){swpl_exception_raise_named("TypeError",what);return NULL;}
  for(size_t i=0;i<bytes->len;i++)if(bytes->items[i]<0||bytes->items[i]>255){swpl_exception_raise_named("ValueError","byte values must be in 0..255");return NULL;}
  unsigned char *copy=(unsigned char*)malloc(bytes->len?bytes->len:1);
  if(!copy){swpl_exception_raise_named("MemoryError","unable to allocate byte buffer");return NULL;}
  for(size_t i=0;i<bytes->len;i++)copy[i]=(unsigned char)bytes->items[i];
  *length_out=bytes->len;
  return copy;
}
static void *swpl_crypto_bytes_list(const unsigned char *data,size_t length){
  void *list=swpl_list_new();
  if(!list)return NULL;
  for(size_t i=0;i<length;i++){
    swpl_list_push(list,(int64_t)data[i]);
    if(swpl_exception_pending())return list;
  }
  return list;
}
static uint32_t swpl_crypto_load32le(const unsigned char *p){return (uint32_t)p[0]|((uint32_t)p[1]<<8)|((uint32_t)p[2]<<16)|((uint32_t)p[3]<<24);}
static uint32_t swpl_crypto_load32be(const unsigned char *p){return ((uint32_t)p[0]<<24)|((uint32_t)p[1]<<16)|((uint32_t)p[2]<<8)|(uint32_t)p[3];}
static void swpl_crypto_store32le(unsigned char *p,uint32_t v){p[0]=(unsigned char)v;p[1]=(unsigned char)(v>>8);p[2]=(unsigned char)(v>>16);p[3]=(unsigned char)(v>>24);}
static uint64_t swpl_crypto_load64be(const unsigned char *p){uint64_t v=0;for(int i=0;i<8;i++)v=(v<<8)|(uint64_t)p[i];return v;}
static void swpl_crypto_store64be(unsigned char *p,uint64_t v){for(int i=7;i>=0;i--){p[i]=(unsigned char)v;v>>=8;}}
static uint32_t swpl_crypto_rotr32(uint32_t x,unsigned int n){return (x>>n)|(x<<(32U-n));}
static uint64_t swpl_crypto_rotr64(uint64_t x,unsigned int n){return (x>>n)|(x<<(64U-n));}

enum SwplCryptoAlgo {
  SWPL_CRYPTO_MD5=0,SWPL_CRYPTO_SHA1,SWPL_CRYPTO_SHA224,SWPL_CRYPTO_SHA256,
  SWPL_CRYPTO_SHA384,SWPL_CRYPTO_SHA512,SWPL_CRYPTO_BLAKE2B,
  SWPL_CRYPTO_SHA3_224,SWPL_CRYPTO_SHA3_256,SWPL_CRYPTO_SHA3_384,SWPL_CRYPTO_SHA3_512
};
static int swpl_crypto_algo_from_name(const char *name,size_t length,int *algo,size_t *digest_length,size_t *block_length){
  char norm[32];size_t n=0;
  for(size_t i=0;i<length;i++){
    unsigned char c=(unsigned char)name[i];
    if(c=='-'||c=='_')continue;
    if(c>='A'&&c<='Z')c=(unsigned char)(c-'A'+'a');
    if(n>=sizeof(norm)-1)return 0;
    norm[n++]=(char)c;
  }
  norm[n]='\0';
  struct {const char *name;int algo;size_t digest;size_t block;} table[]={
    {"md5",SWPL_CRYPTO_MD5,16,64},{"sha1",SWPL_CRYPTO_SHA1,20,64},
    {"sha224",SWPL_CRYPTO_SHA224,28,64},{"sha256",SWPL_CRYPTO_SHA256,32,64},
    {"sha384",SWPL_CRYPTO_SHA384,48,128},{"sha512",SWPL_CRYPTO_SHA512,64,128},
    {"blake2b",SWPL_CRYPTO_BLAKE2B,64,128},
    {"sha3224",SWPL_CRYPTO_SHA3_224,28,144},{"sha3256",SWPL_CRYPTO_SHA3_256,32,136},
    {"sha3384",SWPL_CRYPTO_SHA3_384,48,104},{"sha3512",SWPL_CRYPTO_SHA3_512,64,72},
  };
  for(size_t i=0;i<sizeof(table)/sizeof(table[0]);i++){
    if(strcmp(norm,table[i].name)==0){*algo=table[i].algo;*digest_length=table[i].digest;*block_length=table[i].block;return 1;}
  }
  return 0;
}
static void swpl_crypto_md5(const unsigned char *data,size_t length,unsigned char digest[16]){
  static const uint32_t K[64]={
    0xd76aa478U,0xe8c7b756U,0x242070dbU,0xc1bdceeeU,0xf57c0fafU,0x4787c62aU,0xa8304613U,0xfd469501U,
    0x698098d8U,0x8b44f7afU,0xffff5bb1U,0x895cd7beU,0x6b901122U,0xfd987193U,0xa679438eU,0x49b40821U,
    0xf61e2562U,0xc040b340U,0x265e5a51U,0xe9b6c7aaU,0xd62f105dU,0x02441453U,0xd8a1e681U,0xe7d3fbc8U,
    0x21e1cde6U,0xc33707d6U,0xf4d50d87U,0x455a14edU,0xa9e3e905U,0xfcefa3f8U,0x676f02d9U,0x8d2a4c8aU,
    0xfffa3942U,0x8771f681U,0x6d9d6122U,0xfde5380cU,0xa4beea44U,0x4bdecfa9U,0xf6bb4b60U,0xbebfbc70U,
    0x289b7ec6U,0xeaa127faU,0xd4ef3085U,0x04881d05U,0xd9d4d039U,0xe6db99e5U,0x1fa27cf8U,0xc4ac5665U,
    0xf4292244U,0x432aff97U,0xab9423a7U,0xfc93a039U,0x655b59c3U,0x8f0ccc92U,0xffeff47dU,0x85845dd1U,
    0x6fa87e4fU,0xfe2ce6e0U,0xa3014314U,0x4e0811a1U,0xf7537e82U,0xbd3af235U,0x2ad7d2bbU,0xeb86d391U};
  static const unsigned int S[64]={
    7,12,17,22,7,12,17,22,7,12,17,22,7,12,17,22,
    5,9,14,20,5,9,14,20,5,9,14,20,5,9,14,20,
    4,11,16,23,4,11,16,23,4,11,16,23,4,11,16,23,
    6,10,15,21,6,10,15,21,6,10,15,21,6,10,15,21};
  uint32_t h[4]={0x67452301U,0xEFCDAB89U,0x98BADCFEU,0x10325476U};
  uint64_t bit_length=(uint64_t)length*8U;
  size_t padded=((length+9+63)/64)*64;
  unsigned char *block=(unsigned char*)calloc(padded,1);
  if(!block){memset(digest,0,16);return;}
  if(length)memcpy(block,data,length);
  block[length]=0x80;
  for(int i=0;i<8;i++)block[padded-8+(size_t)i]=(unsigned char)((bit_length>>(8*i))&0xFFU);
  for(size_t offset=0;offset<padded;offset+=64){
    uint32_t w[16];
    for(int i=0;i<16;i++)w[i]=swpl_crypto_load32le(block+offset+(size_t)i*4);
    uint32_t a=h[0],b=h[1],c=h[2],d=h[3];
    for(int i=0;i<64;i++){
      uint32_t f;unsigned int g;
      if(i<16){f=(b&c)|((~b)&d);g=(unsigned int)i;}
      else if(i<32){f=(d&b)|((~d)&c);g=(unsigned int)((5*i+1)%16);}
      else if(i<48){f=b^c^d;g=(unsigned int)((3*i+5)%16);}
      else{f=c^(b|(~d));g=(unsigned int)((7*i)%16);}
      uint32_t tmp=d;d=c;c=b;
      b=b+(((a+f+K[i]+w[g])<<S[i])|((a+f+K[i]+w[g])>>(32U-S[i])));
      a=tmp;
    }
    h[0]+=a;h[1]+=b;h[2]+=c;h[3]+=d;
  }
  free(block);
  for(int i=0;i<4;i++)swpl_crypto_store32le(digest+(size_t)i*4,h[i]);
}
static void swpl_crypto_sha256_family(const uint32_t iv[8],const unsigned char *data,size_t length,unsigned char *digest,size_t digest_length){
  static const uint32_t K[64]={
    0x428a2f98U,0x71374491U,0xb5c0fbcfU,0xe9b5dba5U,0x3956c25bU,0x59f111f1U,0x923f82a4U,0xab1c5ed5U,
    0xd807aa98U,0x12835b01U,0x243185beU,0x550c7dc3U,0x72be5d74U,0x80deb1feU,0x9bdc06a7U,0xc19bf174U,
    0xe49b69c1U,0xefbe4786U,0x0fc19dc6U,0x240ca1ccU,0x2de92c6fU,0x4a7484aaU,0x5cb0a9dcU,0x76f988daU,
    0x983e5152U,0xa831c66dU,0xb00327c8U,0xbf597fc7U,0xc6e00bf3U,0xd5a79147U,0x06ca6351U,0x14292967U,
    0x27b70a85U,0x2e1b2138U,0x4d2c6dfcU,0x53380d13U,0x650a7354U,0x766a0abbU,0x81c2c92eU,0x92722c85U,
    0xa2bfe8a1U,0xa81a664bU,0xc24b8b70U,0xc76c51a3U,0xd192e819U,0xd6990624U,0xf40e3585U,0x106aa070U,
    0x19a4c116U,0x1e376c08U,0x2748774cU,0x34b0bcb5U,0x391c0cb3U,0x4ed8aa4aU,0x5b9cca4fU,0x682e6ff3U,
    0x748f82eeU,0x78a5636fU,0x84c87814U,0x8cc70208U,0x90befffaU,0xa4506cebU,0xbef9a3f7U,0xc67178f2U};
  uint32_t h[8];memcpy(h,iv,sizeof(h));
  uint64_t bit_length=(uint64_t)length*8U;
  size_t padded=((length+9+63)/64)*64;
  unsigned char *block=(unsigned char*)calloc(padded,1);
  if(!block){memset(digest,0,digest_length);return;}
  if(length)memcpy(block,data,length);
  block[length]=0x80;
  for(int i=0;i<8;i++)block[padded-1-(size_t)i]=(unsigned char)((bit_length>>(8*i))&0xFFU);
  for(size_t offset=0;offset<padded;offset+=64){
    uint32_t w[64];
    for(int i=0;i<16;i++)w[i]=swpl_crypto_load32be(block+offset+(size_t)i*4);
    for(int i=16;i<64;i++){
      uint32_t s0=swpl_crypto_rotr32(w[i-15],7)^swpl_crypto_rotr32(w[i-15],18)^(w[i-15]>>3);
      uint32_t s1=swpl_crypto_rotr32(w[i-2],17)^swpl_crypto_rotr32(w[i-2],19)^(w[i-2]>>10);
      w[i]=w[i-16]+s0+w[i-7]+s1;
    }
    uint32_t a=h[0],b=h[1],c=h[2],d=h[3],e=h[4],f=h[5],g=h[6],hh=h[7];
    for(int i=0;i<64;i++){
      uint32_t S1=swpl_crypto_rotr32(e,6)^swpl_crypto_rotr32(e,11)^swpl_crypto_rotr32(e,25);
      uint32_t ch=(e&f)^((~e)&g);
      uint32_t t1=hh+S1+ch+K[i]+w[i];
      uint32_t S0=swpl_crypto_rotr32(a,2)^swpl_crypto_rotr32(a,13)^swpl_crypto_rotr32(a,22);
      uint32_t maj=(a&b)^(a&c)^(b&c);
      uint32_t t2=S0+maj;
      hh=g;g=f;f=e;e=d+t1;d=c;c=b;b=a;a=t1+t2;
    }
    h[0]+=a;h[1]+=b;h[2]+=c;h[3]+=d;h[4]+=e;h[5]+=f;h[6]+=g;h[7]+=hh;
  }
  free(block);
  for(size_t i=0;i<digest_length;i++)digest[i]=(unsigned char)((h[i/4]>>(24-(8*(i%4))))&0xFFU);
}
static void swpl_crypto_sha512_family(const uint64_t iv[8],const unsigned char *data,size_t length,unsigned char *digest,size_t digest_length){
  static const uint64_t K[80]={
    0x428a2f98d728ae22ULL,0x7137449123ef65cdULL,0xb5c0fbcfec4d3b2fULL,0xe9b5dba58189dbbcULL,
    0x3956c25bf348b538ULL,0x59f111f1b605d019ULL,0x923f82a4af194f9bULL,0xab1c5ed5da6d8118ULL,
    0xd807aa98a3030242ULL,0x12835b0145706fbeULL,0x243185be4ee4b28cULL,0x550c7dc3d5ffb4e2ULL,
    0x72be5d74f27b896fULL,0x80deb1fe3b1696b1ULL,0x9bdc06a725c71235ULL,0xc19bf174cf692694ULL,
    0xe49b69c19ef14ad2ULL,0xefbe4786384f25e3ULL,0x0fc19dc68b8cd5b5ULL,0x240ca1cc77ac9c65ULL,
    0x2de92c6f592b0275ULL,0x4a7484aa6ea6e483ULL,0x5cb0a9dcbd41fbd4ULL,0x76f988da831153b5ULL,
    0x983e5152ee66dfabULL,0xa831c66d2db43210ULL,0xb00327c898fb213fULL,0xbf597fc7beef0ee4ULL,
    0xc6e00bf33da88fc2ULL,0xd5a79147930aa725ULL,0x06ca6351e003826fULL,0x142929670a0e6e70ULL,
    0x27b70a8546d22ffcULL,0x2e1b21385c26c926ULL,0x4d2c6dfc5ac42aedULL,0x53380d139d95b3dfULL,
    0x650a73548baf63deULL,0x766a0abb3c77b2a8ULL,0x81c2c92e47edaee6ULL,0x92722c851482353bULL,
    0xa2bfe8a14cf10364ULL,0xa81a664bbc423001ULL,0xc24b8b70d0f89791ULL,0xc76c51a30654be30ULL,
    0xd192e819d6ef5218ULL,0xd69906245565a910ULL,0xf40e35855771202aULL,0x106aa07032bbd1b8ULL,
    0x19a4c116b8d2d0c8ULL,0x1e376c085141ab53ULL,0x2748774cdf8eeb99ULL,0x34b0bcb5e19b48a8ULL,
    0x391c0cb3c5c95a63ULL,0x4ed8aa4ae3418acbULL,0x5b9cca4f7763e373ULL,0x682e6ff3d6b2b8a3ULL,
    0x748f82ee5defb2fcULL,0x78a5636f43172f60ULL,0x84c87814a1f0ab72ULL,0x8cc702081a6439ecULL,
    0x90befffa23631e28ULL,0xa4506cebde82bde9ULL,0xbef9a3f7b2c67915ULL,0xc67178f2e372532bULL,
    0xca273eceea26619cULL,0xd186b8c721c0c207ULL,0xeada7dd6cde0eb1eULL,0xf57d4f7fee6ed178ULL,
    0x06f067aa72176fbaULL,0x0a637dc5a2c898a6ULL,0x113f9804bef90daeULL,0x1b710b35131c471bULL,
    0x28db77f523047d84ULL,0x32caab7b40c72493ULL,0x3c9ebe0a15c9bebcULL,0x431d67c49c100d4cULL,
    0x4cc5d4becb3e42b6ULL,0x597f299cfc657e2aULL,0x5fcb6fab3ad6faecULL,0x6c44198c4a475817ULL};
  uint64_t h[8];memcpy(h,iv,sizeof(h));
  /* Lengths below 2^61 bytes fit the low 64 bits; the high eight
   * padding bytes stay zero from calloc, as the spec requires. */
  uint64_t bit_length=(uint64_t)length*8U;
  size_t padded=((length+17+127)/128)*128;
  unsigned char *block=(unsigned char*)calloc(padded,1);
  if(!block){memset(digest,0,digest_length);return;}
  if(length)memcpy(block,data,length);
  block[length]=0x80;
  for(int i=0;i<8;i++)block[padded-1-(size_t)i]=(unsigned char)((bit_length>>(8*i))&0xFFU);
  for(size_t offset=0;offset<padded;offset+=128){
    uint64_t w[80];
    for(int i=0;i<16;i++)w[i]=swpl_crypto_load64be(block+offset+(size_t)i*8);
    for(int i=16;i<80;i++){
      uint64_t s0=swpl_crypto_rotr64(w[i-15],1)^swpl_crypto_rotr64(w[i-15],8)^(w[i-15]>>7);
      uint64_t s1=swpl_crypto_rotr64(w[i-2],19)^swpl_crypto_rotr64(w[i-2],61)^(w[i-2]>>6);
      w[i]=w[i-16]+s0+w[i-7]+s1;
    }
    uint64_t a=h[0],b=h[1],c=h[2],d=h[3],e=h[4],f=h[5],g=h[6],hh=h[7];
    for(int i=0;i<80;i++){
      uint64_t S1=swpl_crypto_rotr64(e,14)^swpl_crypto_rotr64(e,18)^swpl_crypto_rotr64(e,41);
      uint64_t ch=(e&f)^((~e)&g);
      uint64_t t1=hh+S1+ch+K[i]+w[i];
      uint64_t S0=swpl_crypto_rotr64(a,28)^swpl_crypto_rotr64(a,34)^swpl_crypto_rotr64(a,39);
      uint64_t maj=(a&b)^(a&c)^(b&c);
      uint64_t t2=S0+maj;
      hh=g;g=f;f=e;e=d+t1;d=c;c=b;b=a;a=t1+t2;
    }
    h[0]+=a;h[1]+=b;h[2]+=c;h[3]+=d;h[4]+=e;h[5]+=f;h[6]+=g;h[7]+=hh;
  }
  free(block);
  for(size_t i=0;i<digest_length;i++)digest[i]=(unsigned char)((h[i/8]>>(56-(8*(i%8))))&0xFFU);
}
static void swpl_crypto_blake2b(const unsigned char *data,size_t length,size_t out_length,unsigned char *digest){
  static const uint64_t IV[8]={
    0x6a09e667f3bcc908ULL,0xbb67ae8584caa73bULL,0x3c6ef372fe94f82bULL,0xa54ff53a5f1d36f1ULL,
    0x510e527fade682d1ULL,0x9b05688c2b3e6c1fULL,0x1f83d9abfb41bd6bULL,0x5be0cd19137e2179ULL};
  static const unsigned char SIGMA[12][16]={
    {0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15},
    {14,10,4,8,9,15,13,6,1,12,0,2,11,7,5,3},
    {11,8,12,0,5,2,15,13,10,14,3,6,7,1,9,4},
    {7,9,3,1,13,12,11,14,2,6,5,10,4,0,15,8},
    {9,0,5,7,2,4,10,15,14,1,11,12,6,8,3,13},
    {2,12,6,10,0,11,8,3,4,13,7,5,15,14,1,9},
    {12,5,1,15,14,13,4,10,0,7,6,3,9,2,8,11},
    {13,11,7,14,12,1,3,9,5,0,15,4,8,6,2,10},
    {6,15,14,9,11,3,0,8,12,2,13,7,1,4,10,5},
    {10,2,8,4,7,6,1,5,15,11,9,14,3,12,13,0},
    {0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15},
    {14,10,4,8,9,15,13,6,1,12,0,2,11,7,5,3}};
  uint64_t h[8];memcpy(h,IV,sizeof(h));
  h[0]^=0x01010000ULL^(uint64_t)out_length; /* fanout=1, depth=1, no key/salt/person */
  uint64_t counter=0;size_t offset=0;
  for(;;){
    size_t remaining=length-offset;
    size_t block_length=remaining>128?128:remaining;
    int last=block_length==remaining;
    unsigned char block[128];memset(block,0,sizeof(block));
    if(block_length)memcpy(block,data+offset,block_length);
    counter+=(uint64_t)block_length;
    uint64_t m[16];
    for(int i=0;i<16;i++){uint64_t v=0;for(int j=7;j>=0;j--)v=(v<<8)|(uint64_t)block[(size_t)i*8+(size_t)j];m[i]=v;}
    uint64_t v[16];memcpy(v,h,sizeof(h));memcpy(v+8,IV,sizeof(IV));
    v[12]^=counter;v[13]^=counter>>32;
    if(last)v[14]=~v[14];
    for(int round=0;round<12;round++){
      const unsigned char *s=SIGMA[round];
      #define SWPL_B2_G(a,b,c,d,x,y) \
        v[a]=v[a]+v[b]+(x); v[d]=swpl_crypto_rotr64(v[d]^v[a],32); \
        v[c]=v[c]+v[d]; v[b]=swpl_crypto_rotr64(v[b]^v[c],24); \
        v[a]=v[a]+v[b]+(y); v[d]=swpl_crypto_rotr64(v[d]^v[a],16); \
        v[c]=v[c]+v[d]; v[b]=swpl_crypto_rotr64(v[b]^v[c],63);
      SWPL_B2_G(0,4,8,12,m[s[0]],m[s[1]]); SWPL_B2_G(1,5,9,13,m[s[2]],m[s[3]]);
      SWPL_B2_G(2,6,10,14,m[s[4]],m[s[5]]); SWPL_B2_G(3,7,11,15,m[s[6]],m[s[7]]);
      SWPL_B2_G(0,5,10,15,m[s[8]],m[s[9]]); SWPL_B2_G(1,6,11,12,m[s[10]],m[s[11]]);
      SWPL_B2_G(2,7,8,13,m[s[12]],m[s[13]]); SWPL_B2_G(3,4,9,14,m[s[14]],m[s[15]]);
      #undef SWPL_B2_G
    }
    for(int i=0;i<8;i++)h[i]^=v[i]^v[i+8];
    swpl_crypto_wipe(block,sizeof(block));
    if(last)break;
    offset+=block_length;
  }
  unsigned char full[64];
  for(int i=0;i<8;i++){uint64_t w=h[i];for(int j=0;j<8;j++)full[(size_t)i*8+(size_t)j]=(unsigned char)(w>>(8*j));}
  memcpy(digest,full,out_length);
  swpl_crypto_wipe(full,sizeof(full));
}
static uint64_t swpl_crypto_rotl64(uint64_t x,unsigned int n){return n?(x<<n)|(x>>(64U-n)):x;}
static void swpl_crypto_keccak_f1600(uint64_t state[25]){
  static const uint64_t RC[24]={
    0x0000000000000001ULL,0x0000000000008082ULL,0x800000000000808AULL,0x8000000080008000ULL,
    0x000000000000808BULL,0x0000000080000001ULL,0x8000000080008081ULL,0x8000000000008009ULL,
    0x000000000000008AULL,0x0000000000000088ULL,0x0000000080008009ULL,0x000000008000000AULL,
    0x000000008000808BULL,0x800000000000008BULL,0x8000000000008089ULL,0x8000000000008003ULL,
    0x8000000000008002ULL,0x8000000000000080ULL,0x000000000000800AULL,0x800000008000000AULL,
    0x8000000080008081ULL,0x8000000000008080ULL,0x0000000080000001ULL,0x8000000080008008ULL};
  static const unsigned int ROT[5][5]={
    {0,36,3,41,18},{1,44,10,45,2},{62,6,43,15,61},{28,55,25,21,56},{27,20,39,8,14}};
  for(int round=0;round<24;round++){
    uint64_t C[5],D[5],B[25];
    for(int x=0;x<5;x++)C[x]=state[x]^state[x+5]^state[x+10]^state[x+15]^state[x+20];
    for(int x=0;x<5;x++)D[x]=C[(x+4)%5]^swpl_crypto_rotl64(C[(x+1)%5],1);
    for(int x=0;x<5;x++)for(int y=0;y<5;y++)state[x+5*y]^=D[x];
    for(int x=0;x<5;x++)for(int y=0;y<5;y++){
      int nx=y,ny=(2*x+3*y)%5;
      B[nx+5*ny]=swpl_crypto_rotl64(state[x+5*y],ROT[x][y]);
    }
    for(int x=0;x<5;x++)for(int y=0;y<5;y++)
      state[x+5*y]=B[x+5*y]^((~B[(x+1)%5+5*y])&B[(x+2)%5+5*y]);
    state[0]^=RC[round];
  }
}
static void swpl_crypto_sha3(const unsigned char *data,size_t length,size_t rate,size_t out_length,unsigned char *digest){
  uint64_t state[25];memset(state,0,sizeof(state));
  size_t offset=0;
  while(length-offset>=rate){
    for(size_t i=0;i<rate;i++){size_t lane=i/8;state[lane]^=((uint64_t)data[offset+i])<<(8*(i%8));}
    swpl_crypto_keccak_f1600(state);
    offset+=rate;
  }
  unsigned char block[200];memset(block,0,sizeof(block));
  size_t remaining=length-offset;
  if(remaining)memcpy(block,data+offset,remaining);
  block[remaining]^=0x06; /* SHA-3 domain suffix 01 + pad10*1 */
  block[rate-1]^=0x80;
  for(size_t i=0;i<rate;i++){size_t lane=i/8;state[lane]^=((uint64_t)block[i])<<(8*(i%8));}
  swpl_crypto_wipe(block,sizeof(block));
  swpl_crypto_keccak_f1600(state);
  for(size_t i=0;i<out_length;i++){size_t lane=i/8;digest[i]=(unsigned char)((state[lane]>>(8*(i%8)))&0xFFU);}
  swpl_crypto_wipe(state,sizeof(state));
}
static int swpl_crypto_hash_bytes(int algo,const unsigned char *data,size_t length,unsigned char *out,size_t *out_length){
  static const uint32_t IV256[8]={0x6a09e667U,0xbb67ae85U,0x3c6ef372U,0xa54ff53aU,0x510e527fU,0x9b05688cU,0x1f83d9abU,0x5be0cd19U};
  static const uint32_t IV224[8]={0xc1059ed8U,0x367cd507U,0x3070dd17U,0xf70e5939U,0xffc00b31U,0x68581511U,0x64f98fa7U,0xbefa4fa4U};
  static const uint64_t IV512[8]={0x6a09e667f3bcc908ULL,0xbb67ae8584caa73bULL,0x3c6ef372fe94f82bULL,0xa54ff53a5f1d36f1ULL,0x510e527fade682d1ULL,0x9b05688c2b3e6c1fULL,0x1f83d9abfb41bd6bULL,0x5be0cd19137e2179ULL};
  static const uint64_t IV384[8]={0xcbbb9d5dc1059ed8ULL,0x629a292a367cd507ULL,0x9159015a3070dd17ULL,0x152fecd8f70e5939ULL,0x67332667ffc00b31ULL,0x8eb44a8768581511ULL,0xdb0c2e0d64f98fa7ULL,0x47b5481dbefa4fa4ULL};
  switch(algo){
    case SWPL_CRYPTO_MD5:swpl_crypto_md5(data,length,out);*out_length=16;return 1;
    case SWPL_CRYPTO_SHA1:swpl_ws_sha1(data,length,out);*out_length=20;return 1;
    case SWPL_CRYPTO_SHA224:swpl_crypto_sha256_family(IV224,data,length,out,28);*out_length=28;return 1;
    case SWPL_CRYPTO_SHA256:swpl_crypto_sha256_family(IV256,data,length,out,32);*out_length=32;return 1;
    case SWPL_CRYPTO_SHA384:swpl_crypto_sha512_family(IV384,data,length,out,48);*out_length=48;return 1;
    case SWPL_CRYPTO_SHA512:swpl_crypto_sha512_family(IV512,data,length,out,64);*out_length=64;return 1;
    case SWPL_CRYPTO_BLAKE2B:swpl_crypto_blake2b(data,length,64,out);*out_length=64;return 1;
    case SWPL_CRYPTO_SHA3_224:swpl_crypto_sha3(data,length,144,28,out);*out_length=28;return 1;
    case SWPL_CRYPTO_SHA3_256:swpl_crypto_sha3(data,length,136,32,out);*out_length=32;return 1;
    case SWPL_CRYPTO_SHA3_384:swpl_crypto_sha3(data,length,104,48,out);*out_length=48;return 1;
    case SWPL_CRYPTO_SHA3_512:swpl_crypto_sha3(data,length,72,64,out);*out_length=64;return 1;
    default:return 0;
  }
}
static void *swpl_crypto_empty_list_on_error(void){
  void *list=swpl_list_new();return list;
}
void *swpl_crypto_hash_id(int64_t algo_id,void *data){
  const char *name=swpl_string_lookup(algo_id);
  if(!name){swpl_exception_raise_named("ValueError","crypto_hash expects a valid algorithm name");return swpl_crypto_empty_list_on_error();}
  int algo=0;size_t digest_length=0,block_length=0;
  if(!swpl_crypto_algo_from_name(name,swpl_cached_bytelen(algo_id,name),&algo,&digest_length,&block_length)){
    swpl_exception_raise_named("ValueError","unsupported hash algorithm");return swpl_crypto_empty_list_on_error();
  }
  size_t length=0;unsigned char *bytes=swpl_crypto_list_bytes(data,&length,"crypto_hash expects a byte list");
  if(!bytes)return swpl_crypto_empty_list_on_error();
  unsigned char digest[64];size_t produced=0;
  int ok=swpl_crypto_hash_bytes(algo,bytes,length,digest,&produced);
  swpl_crypto_wipe(bytes,length);free(bytes);
  if(!ok){swpl_exception_raise_named("ValueError","unsupported hash algorithm");return swpl_crypto_empty_list_on_error();}
  void *list=swpl_crypto_bytes_list(digest,produced);
  swpl_crypto_wipe(digest,sizeof(digest));
  return list;
}
void *swpl_crypto_hmac_id(int64_t algo_id,void *key_data,void *msg_data){
  const char *name=swpl_string_lookup(algo_id);
  if(!name){swpl_exception_raise_named("ValueError","crypto_hmac expects a valid algorithm name");return swpl_crypto_empty_list_on_error();}
  int algo=0;size_t digest_length=0,block_length=0;
  if(!swpl_crypto_algo_from_name(name,swpl_cached_bytelen(algo_id,name),&algo,&digest_length,&block_length)){
    swpl_exception_raise_named("ValueError","unsupported hash algorithm for HMAC");return swpl_crypto_empty_list_on_error();
  }
  size_t key_length=0,msg_length=0;
  unsigned char *key=swpl_crypto_list_bytes(key_data,&key_length,"crypto_hmac expects a byte-list key");
  if(!key)return swpl_crypto_empty_list_on_error();
  unsigned char *msg=swpl_crypto_list_bytes(msg_data,&msg_length,"crypto_hmac expects a byte-list message");
  if(!msg){swpl_crypto_wipe(key,key_length);free(key);return swpl_crypto_empty_list_on_error();}
  unsigned char *key_block=(unsigned char*)calloc(block_length,1);
  unsigned char *inner=(unsigned char*)malloc(block_length+msg_length);
  unsigned char *inner_digest=(unsigned char*)malloc(digest_length);
  unsigned char *outer=(unsigned char*)malloc(block_length+digest_length);
  unsigned char *result=(unsigned char*)malloc(digest_length);
  if(!key_block||!inner||!inner_digest||!outer||!result){
    if(key_block)swpl_crypto_wipe(key_block,block_length);
    free(key_block);free(inner);free(inner_digest);free(outer);free(result);
    swpl_crypto_wipe(key,key_length);free(key);swpl_crypto_wipe(msg,msg_length);free(msg);
    swpl_exception_raise_named("MemoryError","unable to allocate HMAC buffers");
    return swpl_crypto_empty_list_on_error();
  }
  if(key_length>block_length){
    size_t hashed=0;swpl_crypto_hash_bytes(algo,key,key_length,key_block,&hashed);
  }else if(key_length){
    memcpy(key_block,key,key_length);
  }
  swpl_crypto_wipe(key,key_length);free(key);
  for(size_t i=0;i<block_length;i++)inner[i]=(unsigned char)(key_block[i]^0x36);
  if(msg_length)memcpy(inner+block_length,msg,msg_length);
  swpl_crypto_wipe(msg,msg_length);free(msg);
  size_t inner_length=0;swpl_crypto_hash_bytes(algo,inner,block_length+msg_length,inner_digest,&inner_length);
  swpl_crypto_wipe(inner,block_length+msg_length);
  for(size_t i=0;i<block_length;i++)outer[i]=(unsigned char)(key_block[i]^0x5c);
  memcpy(outer+block_length,inner_digest,digest_length);
  size_t produced=0;swpl_crypto_hash_bytes(algo,outer,block_length+digest_length,result,&produced);
  swpl_crypto_wipe(key_block,block_length);
  swpl_crypto_wipe(inner_digest,digest_length);
  swpl_crypto_wipe(outer,block_length+digest_length);
  free(key_block);free(inner);free(inner_digest);free(outer);
  void *list=swpl_crypto_bytes_list(result,produced);
  swpl_crypto_wipe(result,digest_length);free(result);
  return list;
}
void *swpl_crypto_random_bytes(int64_t count){
  if(count<0||count>16777216){swpl_exception_raise_named("ValueError","crypto_random_bytes count out of range");return swpl_crypto_empty_list_on_error();}
  unsigned char *buffer=(unsigned char*)malloc(count?(size_t)count:1);
  if(!buffer){swpl_exception_raise_named("MemoryError","unable to allocate random bytes");return swpl_crypto_empty_list_on_error();}
  if(!swpl_crypto_secure_random(buffer,(size_t)count)){
    swpl_crypto_wipe(buffer,(size_t)count);free(buffer);
    swpl_exception_raise_named("RuntimeError","unable to obtain cryptographically secure randomness");
    return swpl_crypto_empty_list_on_error();
  }
  void *list=swpl_crypto_bytes_list(buffer,(size_t)count);
  swpl_crypto_wipe(buffer,(size_t)count);free(buffer);
  return list;
}
int64_t swpl_crypto_compare_digest(void *a_data,void *b_data){
  size_t a_length=0,b_length=0;
  unsigned char *a=swpl_crypto_list_bytes(a_data,&a_length,"crypto_compare_digest expects byte lists");
  if(!a)return 0;
  unsigned char *b=swpl_crypto_list_bytes(b_data,&b_length,"crypto_compare_digest expects byte lists");
  if(!b){swpl_crypto_wipe(a,a_length);free(a);return 0;}
  size_t longest=a_length>b_length?a_length:b_length;
  uint32_t diff=a_length==b_length?0:1;
  for(size_t i=0;i<longest;i++){
    unsigned char av=i<a_length?a[i]:0;
    unsigned char bv=i<b_length?b[i]:0;
    diff|=(uint32_t)(av^bv);
  }
  swpl_crypto_wipe(a,a_length);free(a);
  swpl_crypto_wipe(b,b_length);free(b);
  return diff==0;
}
/* --- AES-128 (for Fernet), s-boxes generated algorithmically --- */
static unsigned char swpl_aes_sbox[256];
static unsigned char swpl_aes_inv_sbox[256];
static int swpl_aes_tables_ready=0;
static unsigned char swpl_aes_xtime(unsigned char x){return (unsigned char)((x<<1)^((x&0x80)?0x1B:0));}
static unsigned char swpl_aes_gf_mul(unsigned char a,unsigned char b){
  unsigned char r=0;
  while(b){if(b&1)r^=a;a=swpl_aes_xtime(a);b>>=1;}
  return r;
}
static unsigned char swpl_aes_gf_pow(unsigned char a,unsigned int e){
  unsigned char r=1;
  while(e){if(e&1)r=swpl_aes_gf_mul(r,a);a=swpl_aes_gf_mul(a,a);e>>=1;}
  return r;
}
static unsigned char swpl_aes_rotl8(unsigned char x,unsigned int n){return (unsigned char)((x<<n)|(x>>(8U-n)));}
static void swpl_aes_init_tables(void){
  if(swpl_aes_tables_ready)return;
  for(int i=0;i<256;i++){
    unsigned char inv=i?swpl_aes_gf_pow((unsigned char)i,254):0;
    unsigned char s=(unsigned char)(inv^swpl_aes_rotl8(inv,1)^swpl_aes_rotl8(inv,2)^swpl_aes_rotl8(inv,3)^swpl_aes_rotl8(inv,4)^0x63);
    swpl_aes_sbox[i]=s;swpl_aes_inv_sbox[s]=(unsigned char)i;
  }
  swpl_aes_tables_ready=1;
}
static void swpl_aes128_expand_key(const unsigned char key[16],unsigned char rk[176]){
  swpl_aes_init_tables();
  memcpy(rk,key,16);
  unsigned char rcon=1;
  for(int i=16;i<176;i+=4){
    unsigned char temp[4];memcpy(temp,rk+i-4,4);
    if(i%16==0){
      unsigned char first=temp[0];
      temp[0]=(unsigned char)(swpl_aes_sbox[temp[1]]^rcon);
      temp[1]=swpl_aes_sbox[temp[2]];
      temp[2]=swpl_aes_sbox[temp[3]];
      temp[3]=swpl_aes_sbox[first];
      rcon=swpl_aes_xtime(rcon);
    }
    for(int j=0;j<4;j++)rk[i+j]=(unsigned char)(rk[i-16+j]^temp[j]);
  }
}
static void swpl_aes_add_round_key(unsigned char state[16],const unsigned char *rk,size_t offset){
  for(int i=0;i<16;i++)state[i]^=rk[offset+(size_t)i];
}
static void swpl_aes_encrypt_block(const unsigned char rk[176],const unsigned char in[16],unsigned char out[16]){
  unsigned char state[16];memcpy(state,in,16);
  swpl_aes_add_round_key(state,rk,0);
  for(int round=1;round<=10;round++){
    for(int i=0;i<16;i++)state[i]=swpl_aes_sbox[state[i]];
    unsigned char shifted[16];
    for(int r=0;r<4;r++)for(int c=0;c<4;c++)shifted[r+4*c]=state[r+4*((c+r)%4)];
    memcpy(state,shifted,16);
    if(round<10){
      for(int c=0;c<4;c++){
        unsigned char *col=state+4*c;
        unsigned char a0=col[0],a1=col[1],a2=col[2],a3=col[3];
        col[0]=(unsigned char)(swpl_aes_gf_mul(a0,2)^swpl_aes_gf_mul(a1,3)^a2^a3);
        col[1]=(unsigned char)(a0^swpl_aes_gf_mul(a1,2)^swpl_aes_gf_mul(a2,3)^a3);
        col[2]=(unsigned char)(a0^a1^swpl_aes_gf_mul(a2,2)^swpl_aes_gf_mul(a3,3));
        col[3]=(unsigned char)(swpl_aes_gf_mul(a0,3)^a1^a2^swpl_aes_gf_mul(a3,2));
      }
    }
    swpl_aes_add_round_key(state,rk,(size_t)round*16);
  }
  memcpy(out,state,16);swpl_crypto_wipe(state,sizeof(state));
}
static void swpl_aes_decrypt_block(const unsigned char rk[176],const unsigned char in[16],unsigned char out[16]){
  unsigned char state[16];memcpy(state,in,16);
  swpl_aes_add_round_key(state,rk,160);
  for(int round=9;round>=1;round--){
    unsigned char shifted[16];
    for(int r=0;r<4;r++)for(int c=0;c<4;c++)shifted[r+4*c]=state[r+4*((c+4-r)%4)];
    memcpy(state,shifted,16);
    for(int i=0;i<16;i++)state[i]=swpl_aes_inv_sbox[state[i]];
    swpl_aes_add_round_key(state,rk,(size_t)round*16);
    for(int c=0;c<4;c++){
      unsigned char *col=state+4*c;
      unsigned char a0=col[0],a1=col[1],a2=col[2],a3=col[3];
      col[0]=(unsigned char)(swpl_aes_gf_mul(a0,14)^swpl_aes_gf_mul(a1,11)^swpl_aes_gf_mul(a2,13)^swpl_aes_gf_mul(a3,9));
      col[1]=(unsigned char)(swpl_aes_gf_mul(a0,9)^swpl_aes_gf_mul(a1,14)^swpl_aes_gf_mul(a2,11)^swpl_aes_gf_mul(a3,13));
      col[2]=(unsigned char)(swpl_aes_gf_mul(a0,13)^swpl_aes_gf_mul(a1,9)^swpl_aes_gf_mul(a2,14)^swpl_aes_gf_mul(a3,11));
      col[3]=(unsigned char)(swpl_aes_gf_mul(a0,11)^swpl_aes_gf_mul(a1,13)^swpl_aes_gf_mul(a2,9)^swpl_aes_gf_mul(a3,14));
    }
  }
  unsigned char shifted[16];
  for(int r=0;r<4;r++)for(int c=0;c<4;c++)shifted[r+4*c]=state[r+4*((c+4-r)%4)];
  memcpy(state,shifted,16);
  for(int i=0;i<16;i++)state[i]=swpl_aes_inv_sbox[state[i]];
  swpl_aes_add_round_key(state,rk,0);
  memcpy(out,state,16);swpl_crypto_wipe(state,sizeof(state));
}
static void swpl_crypto_hmac_sha256(const unsigned char *key,size_t key_length,const unsigned char *data,size_t length,unsigned char out[32]){
  unsigned char key_block[64];memset(key_block,0,sizeof(key_block));
  if(key_length>64){
    size_t produced=0;swpl_crypto_hash_bytes(SWPL_CRYPTO_SHA256,key,key_length,key_block,&produced);
  }else if(key_length){
    memcpy(key_block,key,key_length);
  }
  unsigned char *inner=(unsigned char*)malloc(64+length);
  unsigned char *outer=(unsigned char*)malloc(64+32);
  unsigned char inner_digest[32];
  if(!inner||!outer){free(inner);free(outer);swpl_crypto_wipe(key_block,sizeof(key_block));memset(out,0,32);return;}
  for(int i=0;i<64;i++)inner[i]=(unsigned char)(key_block[i]^0x36);
  if(length)memcpy(inner+64,data,length);
  size_t produced=0;swpl_crypto_hash_bytes(SWPL_CRYPTO_SHA256,inner,64+length,inner_digest,&produced);
  for(int i=0;i<64;i++)outer[i]=(unsigned char)(key_block[i]^0x5C);
  memcpy(outer+64,inner_digest,32);
  swpl_crypto_hash_bytes(SWPL_CRYPTO_SHA256,outer,64+32,out,&produced);
  swpl_crypto_wipe(key_block,sizeof(key_block));
  swpl_crypto_wipe(inner,64+length);free(inner);
  swpl_crypto_wipe(outer,64+32);free(outer);
  swpl_crypto_wipe(inner_digest,sizeof(inner_digest));
}
static char *swpl_crypto_b64url_encode(const unsigned char *data,size_t length){
  static const char alpha[]="ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
  size_t out_length=((length+2)/3)*4;
  char *out=(char*)malloc(out_length+1);
  if(!out)return NULL;
  size_t o=0;
  for(size_t i=0;i<length;i+=3){
    size_t rem=length-i;
    unsigned int a=data[i];
    unsigned int b=rem>1?data[i+1]:0;
    unsigned int c=rem>2?data[i+2]:0;
    out[o++]=alpha[a>>2];
    out[o++]=alpha[((a&3)<<4)|(b>>4)];
    out[o++]=rem>1?alpha[((b&15)<<2)|(c>>6)]:'=';
    out[o++]=rem>2?alpha[c&63]:'=';
  }
  out[o]='\0';
  return out;
}
static int swpl_crypto_b64_value(unsigned char c){
  if(c>='A'&&c<='Z')return c-'A';
  if(c>='a'&&c<='z')return c-'a'+26;
  if(c>='0'&&c<='9')return c-'0'+52;
  if(c=='-'||c=='+')return 62;
  if(c=='_'||c=='/')return 63;
  return -1;
}
static unsigned char *swpl_crypto_b64url_decode(const unsigned char *text,size_t length,size_t *out_length){
  unsigned char *vals=(unsigned char*)malloc(length?length:1);
  if(!vals)return NULL;
  size_t n=0;
  for(size_t i=0;i<length;i++){
    unsigned char c=text[i];
    if(c==' '||c=='\n'||c=='\r'||c=='\t')continue;
    if(c=='=')break;
    int v=swpl_crypto_b64_value(c);
    if(v<0){free(vals);return NULL;}
    vals[n++]=(unsigned char)v;
  }
  /* '=' must be trailing-only: anything non-space after it is invalid */
  for(size_t i=0;i<length;i++){
    if(text[i]=='='){
      for(size_t j=i+1;j<length;j++)if(text[j]!='='&&text[j]!=' '&&text[j]!='\n'&&text[j]!='\r'&&text[j]!='\t'){free(vals);return NULL;}
      break;
    }
  }
  if(n%4==1){free(vals);return NULL;}
  size_t produced=(n/4)*3+(n%4?(size_t)(n%4)-1:0);
  unsigned char *out=(unsigned char*)malloc(produced?produced:1);
  if(!out){free(vals);return NULL;}
  size_t o=0;
  for(size_t i=0;i<n;i+=4){
    size_t chunk=n-i<4?n-i:4;
    unsigned int triple=((unsigned int)vals[i]<<18)|
      ((unsigned int)(chunk>1?vals[i+1]:0)<<12)|
      ((unsigned int)(chunk>2?vals[i+2]:0)<<6)|
      (unsigned int)(chunk>3?vals[i+3]:0);
    out[o++]=(unsigned char)((triple>>16)&255);
    if(chunk>2)out[o++]=(unsigned char)((triple>>8)&255);
    if(chunk>3)out[o++]=(unsigned char)(triple&255);
  }
  swpl_crypto_wipe(vals,length?length:1);free(vals);
  *out_length=produced;
  return out;
}
static int swpl_crypto_parse_fernet_key(int64_t key_id,unsigned char key32[32],const char *error_name,const char *error_message){
  const char *text=swpl_string_lookup(key_id);
  if(!text){swpl_exception_raise_named("ValueError","Fernet key must be a valid string");return 0;}
  size_t length=0;
  unsigned char *decoded=swpl_crypto_b64url_decode((const unsigned char*)text,swpl_cached_bytelen(key_id,text),&length);
  if(!decoded||length!=32){
    if(decoded){swpl_crypto_wipe(decoded,length?length:1);free(decoded);}
    swpl_exception_raise_named(error_name,error_message);
    return 0;
  }
  memcpy(key32,decoded,32);
  swpl_crypto_wipe(decoded,length);free(decoded);
  return 1;
}
static unsigned char *swpl_fernet_encrypt_token(const unsigned char key32[32],const unsigned char *plain,size_t plain_length,uint64_t timestamp,const unsigned char iv[16],size_t *token_length){
  size_t pad_length=16-(plain_length%16);
  size_t cipher_length=plain_length+pad_length;
  size_t binary_length=1+8+16+cipher_length+32;
  unsigned char *binary=(unsigned char*)calloc(binary_length,1);
  if(!binary)return NULL;
  binary[0]=0x80;
  swpl_crypto_store64be(binary+1,timestamp);
  memcpy(binary+9,iv,16);
  unsigned char *padded=(unsigned char*)malloc(cipher_length);
  if(!padded){free(binary);return NULL;}
  if(plain_length)memcpy(padded,plain,plain_length);
  memset(padded+plain_length,(int)pad_length,pad_length);
  unsigned char rk[176];swpl_aes128_expand_key(key32+16,rk);
  unsigned char previous[16];memcpy(previous,iv,16);
  for(size_t off=0;off<cipher_length;off+=16){
    unsigned char block[16];
    for(int i=0;i<16;i++)block[i]=(unsigned char)(padded[off+(size_t)i]^previous[i]);
    swpl_aes_encrypt_block(rk,block,binary+25+off);
    memcpy(previous,binary+25+off,16);
    swpl_crypto_wipe(block,sizeof(block));
  }
  swpl_crypto_wipe(rk,sizeof(rk));swpl_crypto_wipe(previous,sizeof(previous));
  swpl_crypto_wipe(padded,cipher_length);free(padded);
  swpl_crypto_hmac_sha256(key32,16,binary,25+cipher_length,binary+25+cipher_length);
  char *encoded=swpl_crypto_b64url_encode(binary,binary_length);
  swpl_crypto_wipe(binary,binary_length);free(binary);
  if(!encoded)return NULL;
  *token_length=strlen(encoded);
  return (unsigned char*)encoded;
}
static void *swpl_fernet_encrypt_common(int64_t key_id,void *plain_data,int64_t timestamp,int64_t has_timestamp,void *iv_data){
  unsigned char key32[32];
  if(!swpl_crypto_parse_fernet_key(key_id,key32,"ValueError","Fernet key must be 32 url-safe base64-encoded bytes."))return swpl_crypto_empty_list_on_error();
  size_t plain_length=0;
  unsigned char *plain=swpl_crypto_list_bytes(plain_data,&plain_length,"Fernet.encrypt expects a byte list");
  if(!plain){swpl_crypto_wipe(key32,sizeof(key32));return swpl_crypto_empty_list_on_error();}
  unsigned char iv[16];
  uint64_t stamp;
  if(has_timestamp){
    if(timestamp<0){swpl_crypto_wipe(key32,sizeof(key32));swpl_crypto_wipe(plain,plain_length);free(plain);swpl_exception_raise_named("ValueError","Fernet timestamp must be non-negative");return swpl_crypto_empty_list_on_error();}
    stamp=(uint64_t)timestamp;
    size_t iv_length=0;
    unsigned char *iv_bytes=swpl_crypto_list_bytes(iv_data,&iv_length,"Fernet IV expects a byte list");
    if(!iv_bytes){swpl_crypto_wipe(key32,sizeof(key32));swpl_crypto_wipe(plain,plain_length);free(plain);return swpl_crypto_empty_list_on_error();}
    if(iv_length!=16){swpl_crypto_wipe(iv_bytes,iv_length);free(iv_bytes);swpl_crypto_wipe(key32,sizeof(key32));swpl_crypto_wipe(plain,plain_length);free(plain);swpl_exception_raise_named("ValueError","Fernet IV must be exactly 16 bytes");return swpl_crypto_empty_list_on_error();}
    memcpy(iv,iv_bytes,16);swpl_crypto_wipe(iv_bytes,iv_length);free(iv_bytes);
  }else{
    time_t now=time(NULL);
    if(now<0||!swpl_crypto_secure_random(iv,16)){
      swpl_crypto_wipe(key32,sizeof(key32));swpl_crypto_wipe(plain,plain_length);free(plain);
      swpl_exception_raise_named("RuntimeError","unable to obtain cryptographically secure randomness or time");
      return swpl_crypto_empty_list_on_error();
    }
    stamp=(uint64_t)now;
  }
  size_t token_length=0;
  unsigned char *token=swpl_fernet_encrypt_token(key32,plain,plain_length,stamp,iv,&token_length);
  swpl_crypto_wipe(key32,sizeof(key32));
  swpl_crypto_wipe(iv,sizeof(iv));
  swpl_crypto_wipe(plain,plain_length);free(plain);
  if(!token){swpl_exception_raise_named("MemoryError","unable to allocate Fernet token");return swpl_crypto_empty_list_on_error();}
  void *list=swpl_crypto_bytes_list(token,token_length);
  swpl_crypto_wipe(token,token_length);free(token);
  return list;
}
void *swpl_fernet_encrypt_id(int64_t key_id,void *plain_data){
  return swpl_fernet_encrypt_common(key_id,plain_data,0,0,NULL);
}
void *swpl_fernet_encrypt_at_id(int64_t key_id,void *plain_data,int64_t timestamp,void *iv_data){
  return swpl_fernet_encrypt_common(key_id,plain_data,timestamp,1,iv_data);
}
static void *swpl_fernet_decrypt_common(int64_t key_id,void *token_data,int64_t ttl,int64_t now_value,int64_t has_now){
  unsigned char key32[32];
  if(!swpl_crypto_parse_fernet_key(key_id,key32,"InvalidToken","Fernet key must be 32 url-safe base64-encoded bytes."))return swpl_crypto_empty_list_on_error();
  size_t token_length=0;
  unsigned char *token=swpl_crypto_list_bytes(token_data,&token_length,"Fernet.decrypt expects a byte list");
  if(!token){swpl_crypto_wipe(key32,sizeof(key32));return swpl_crypto_empty_list_on_error();}
  size_t binary_length=0;
  unsigned char *binary=swpl_crypto_b64url_decode(token,token_length,&binary_length);
  swpl_crypto_wipe(token,token_length);free(token);
  if(!binary){swpl_crypto_wipe(key32,sizeof(key32));swpl_exception_raise_named("InvalidToken","token is not valid base64url");return swpl_crypto_empty_list_on_error();}
  unsigned char *plain=NULL;size_t plain_length=0;
  const char *failure=NULL;
  if(binary_length<57||binary[0]!=0x80){
    failure="invalid token";
  }else{
    size_t cipher_length=binary_length-57;
    unsigned char expected_mac[32];
    swpl_crypto_hmac_sha256(key32,16,binary,binary_length-32,expected_mac);
    uint32_t diff=0;
    for(size_t i=0;i<32;i++)diff|=(uint32_t)(expected_mac[i]^binary[binary_length-32+i]);
    (void)cipher_length;
    swpl_crypto_wipe(expected_mac,sizeof(expected_mac));
    if(diff!=0){
      failure="token signature invalid";
    }else if(cipher_length%16!=0){
      failure="invalid token";
    }else{
      uint64_t stamp=swpl_crypto_load64be(binary+1);
      uint64_t now;
      if(has_now){now=now_value>0?(uint64_t)now_value:0;}
      else{time_t t=time(NULL);now=t>0?(uint64_t)t:0;}
      if(ttl>=0&&stamp+(uint64_t)ttl<now){
        failure="token expired";
      }else{
        unsigned char rk[176];swpl_aes128_expand_key(key32+16,rk);
        unsigned char *padded=(unsigned char*)malloc(cipher_length?cipher_length:1);
        if(!padded){
          swpl_crypto_wipe(rk,sizeof(rk));
          swpl_crypto_wipe(key32,sizeof(key32));swpl_crypto_wipe(binary,binary_length);free(binary);
          swpl_exception_raise_named("MemoryError","unable to allocate Fernet plaintext");
          return swpl_crypto_empty_list_on_error();
        }
        unsigned char previous[16];memcpy(previous,binary+9,16);
        for(size_t off=0;off<cipher_length;off+=16){
          unsigned char block[16];
          swpl_aes_decrypt_block(rk,binary+25+off,block);
          for(int i=0;i<16;i++)padded[off+(size_t)i]=(unsigned char)(block[i]^previous[i]);
          memcpy(previous,binary+25+off,16);
          swpl_crypto_wipe(block,sizeof(block));
        }
        swpl_crypto_wipe(rk,sizeof(rk));swpl_crypto_wipe(previous,sizeof(previous));
        unsigned int pad_length=padded[cipher_length-1];
        if(pad_length==0||pad_length>16||pad_length>cipher_length){
          failure="invalid token padding";
        }else{
          for(size_t i=0;i<pad_length;i++)if(padded[cipher_length-1-i]!=(unsigned char)pad_length){failure="invalid token padding";break;}
          if(!failure){plain_length=cipher_length-pad_length;plain=(unsigned char*)malloc(plain_length?plain_length:1);}
        }
        if(plain&&plain_length)memcpy(plain,padded,plain_length);
        swpl_crypto_wipe(padded,cipher_length);free(padded);
        if(!failure&&!plain){
          swpl_crypto_wipe(key32,sizeof(key32));swpl_crypto_wipe(binary,binary_length);free(binary);
          swpl_exception_raise_named("MemoryError","unable to allocate Fernet plaintext");
          return swpl_crypto_empty_list_on_error();
        }
      }
    }
  }
  swpl_crypto_wipe(key32,sizeof(key32));
  swpl_crypto_wipe(binary,binary_length);free(binary);
  if(failure){
    if(plain){swpl_crypto_wipe(plain,plain_length);free(plain);}
    swpl_exception_raise_named("InvalidToken",failure);
    return swpl_crypto_empty_list_on_error();
  }
  void *list=swpl_crypto_bytes_list(plain,plain_length);
  swpl_crypto_wipe(plain,plain_length);free(plain);
  return list;
}
void *swpl_fernet_decrypt_id(int64_t key_id,void *token_data,int64_t ttl){
  return swpl_fernet_decrypt_common(key_id,token_data,ttl,0,0);
}
void *swpl_fernet_decrypt_at_id(int64_t key_id,void *token_data,int64_t ttl,int64_t now_value){
  return swpl_fernet_decrypt_common(key_id,token_data,ttl,now_value,1);
}
int64_t swpl_fernet_generate_key_id(void){
  unsigned char key32[32];
  if(!swpl_crypto_secure_random(key32,32)){
    swpl_exception_raise_named("RuntimeError","unable to obtain cryptographically secure randomness");
    return -1;
  }
  char *encoded=swpl_crypto_b64url_encode(key32,32);
  swpl_crypto_wipe(key32,sizeof(key32));
  if(!encoded){swpl_exception_raise_named("MemoryError","unable to encode Fernet key");return -1;}
  return swpl_string_store_owned(encoded);
}
double swpl_sin_f64(double x){return sin(x);}
double swpl_cos_f64(double x){return cos(x);}
double swpl_tan_f64(double x){return tan(x);}
double swpl_asin_f64(double x){if(x<-1.0||x>1.0){swpl_exception_raise_named("ValueError","math domain error: asin argument out of range");return 0.0;}return asin(x);}
double swpl_acos_f64(double x){if(x<-1.0||x>1.0){swpl_exception_raise_named("ValueError","math domain error: acos argument out of range");return 0.0;}return acos(x);}
double swpl_atan_f64(double x){return atan(x);}
double swpl_atan2_f64(double y,double x){return atan2(y,x);}
double swpl_sinh_f64(double x){return sinh(x);}
double swpl_cosh_f64(double x){return cosh(x);}
double swpl_tanh_f64(double x){return tanh(x);}
double swpl_exp_f64(double x){return exp(x);}
double swpl_log_f64(double x){if(!(x>0.0)){swpl_exception_raise_named("ValueError","math domain error: log argument must be positive");return 0.0;}return log(x);}
double swpl_log10_f64(double x){if(!(x>0.0)){swpl_exception_raise_named("ValueError","math domain error: log argument must be positive");return 0.0;}return log10(x);}
double swpl_log2_f64(double x){if(!(x>0.0)){swpl_exception_raise_named("ValueError","math domain error: log argument must be positive");return 0.0;}return log2(x);}
double swpl_math_pow_f64(double base,double exponent){return pow(base,exponent);}
/* ================= Real Tk backend (SWPL_WITH_TK) =================
 * tkinter.swpl drives a genuine Tcl/Tk interpreter (libtcl/libtk) when
 * the build probes it via pkg-config and a display is reachable, so
 * windows really appear and native events fire SWPL callbacks through
 * swpl_object_call. Without SWPL_WITH_TK (or without a display) every
 * entry point is a harmless stub and tkinter stays in its headless
 * model mode, exactly like Python's tkinter on a display-less host. */
static int swpl_tk_quote_needs(const char *s){
  if(!*s)return 1;
  for(const unsigned char *p=(const unsigned char*)s;*p;p++){
    if(isspace(*p)||*p=='"'||*p=='['||*p==']'||*p=='{'||*p=='}'||*p==';'||*p=='$'||*p=='\\')return 1;
  }
  return 0;
}
static int swpl_tk_brace_safe(const char *s){
  int depth=0;
  for(const char *p=s;*p;p++){
    if(*p=='\\'){
      if(p[1]=='\n')return 0;
      p++;
      if(!*p)return 0;
      continue;
    }
    if(*p=='{')depth++;
    else if(*p=='}'){depth--;if(depth<0)return 0;}
  }
  return depth==0;
}
int64_t swpl_tk_quote_id(int64_t text_id){
  const char *s=swpl_string_lookup(text_id);
  if(!s){swpl_exception_raise_named("ValueError","invalid string identifier in tk_quote");return -1;}
  if(!swpl_tk_quote_needs(s))return swpl_string_store_owned(strdup(s));
  if(swpl_tk_brace_safe(s)){
    size_t n=strlen(s);
    char *out=(char*)malloc(n+3);
    if(!out){swpl_exception_raise_named("MemoryError","unable to quote Tcl word");return -1;}
    out[0]='{';memcpy(out+1,s,n);out[n+1]='}';out[n+2]='\0';
    return swpl_string_store_owned(out);
  }
  size_t n=strlen(s);
  char *out=(char*)malloc(n*2+3);
  if(!out){swpl_exception_raise_named("MemoryError","unable to quote Tcl word");return -1;}
  size_t w=0;
  out[w++]='"';
  for(size_t i=0;i<n;i++){
    unsigned char c=(unsigned char)s[i];
    if(c=='\\'||c=='"'||c=='$'||c=='['||c==']'){out[w++]='\\';out[w++]=s[i];}
    else if(c=='\n'){out[w++]='\\';out[w++]='n';}
    else if(c=='\r'){out[w++]='\\';out[w++]='r';}
    else if(c=='\t'){out[w++]='\\';out[w++]='t';}
    else out[w++]=s[i];
  }
  out[w++]='"';out[w]='\0';
  return swpl_string_store_owned(out);
}
#if defined(SWPL_WITH_TK)
#include <tcl.h>
#include <tk.h>
static Tcl_Interp *swpl_tk_interp;
static int swpl_tk_tried;
static int swpl_tk_ok;
typedef struct { char *path; SwplObject *obj; } SwplTkWidgetEntry;
typedef struct { SwplObject *obj; char *method; int64_t arg; } SwplTkCallbackEntry;
static SwplTkWidgetEntry *swpl_tk_widgets;
static size_t swpl_tk_widgets_len,swpl_tk_widgets_cap;
static SwplTkCallbackEntry *swpl_tk_callbacks;
static size_t swpl_tk_callbacks_len,swpl_tk_callbacks_cap;
static SwplObject *swpl_tk_find_widget(const char *path){
  if(!path)return NULL;
  for(size_t i=0;i<swpl_tk_widgets_len;i++)if(strcmp(swpl_tk_widgets[i].path,path)==0)return swpl_tk_widgets[i].obj;
  return NULL;
}
typedef struct { SwplObject *obj; const char *method; int64_t args[4]; size_t argc; } SwplTkCall;
static int64_t swpl_tk_call_thunk(void *ctx){
  SwplTkCall *call=(SwplTkCall*)ctx;
  return swpl_object_call(call->obj,call->method,call->argc?call->args:NULL,call->argc);
}
static int swpl_tk_invoke(SwplObject *obj,const char *method,const int64_t *args,size_t argc){
  SwplTkCall call;
  memset(&call,0,sizeof(call));
  call.obj=obj;call.method=method;call.argc=argc;
  for(size_t i=0;i<argc&&i<4;i++)call.args[i]=args[i];
  int64_t result=0;
  if(swpl_exception_invoke(swpl_tk_call_thunk,&call,&result)){
    const char *etype=swpl_string_lookup(swpl_exception_type());
    const char *emsg=swpl_string_lookup(swpl_exception_message());
    fprintf(stderr,"SWPL Tk callback error (%s): %s\n",etype?etype:"?",emsg?emsg:"");
    swpl_exception_clear();
    if(swpl_tk_interp){
      char message[512];
      (void)snprintf(message,sizeof(message),"SWPL callback raised %s: %s",etype?etype:"exception",emsg?emsg:"");
      Tcl_SetResult(swpl_tk_interp,message,TCL_VOLATILE);
    }
    return TCL_ERROR;
  }
  return TCL_OK;
}
static int swpl_tk_callback_proc(ClientData clientData,Tcl_Interp *interp,int argc,const char **argv){
  (void)interp;(void)argc;(void)argv;
  size_t index=(size_t)(uintptr_t)clientData;
  if(index>=swpl_tk_callbacks_len)return TCL_OK;
  SwplTkCallbackEntry *entry=&swpl_tk_callbacks[index];
  int64_t args[1]={entry->arg};
  return swpl_tk_invoke(entry->obj,entry->method,args,1);
}
static int swpl_tk_event_proc(ClientData clientData,Tcl_Interp *interp,int argc,const char **argv){
  (void)clientData;(void)interp;
  if(argc<6)return TCL_ERROR;
  SwplObject *obj=swpl_tk_find_widget(argv[1]);
  if(!obj){Tcl_SetResult(interp,"unknown SWPL widget path",TCL_STATIC);return TCL_ERROR;}
  int64_t args[4];
  args[0]=swpl_string_store_owned(strdup(argv[2]));
  args[1]=(int64_t)strtoll(argv[3],NULL,10);
  args[2]=(int64_t)strtoll(argv[4],NULL,10);
  args[3]=swpl_string_store_owned(strdup(argv[5]));
  return swpl_tk_invoke(obj,"handle_native_event",args,4);
}
int64_t swpl_tk_available(void){return swpl_tk_ok?1:0;}
int64_t swpl_tk_init(void){
  if(swpl_tk_tried)return swpl_tk_ok?1:0;
  swpl_tk_tried=1;
#if !defined(_WIN32) && !defined(__APPLE__)
  const char *display=getenv("DISPLAY");
  if(!display||!*display)return 0;
#endif
  Tcl_FindExecutable(swpl_process_argv&&swpl_process_argc>0&&swpl_process_argv[0]?swpl_process_argv[0]:"swpl");
  swpl_tk_interp=Tcl_CreateInterp();
  if(!swpl_tk_interp)return 0;
  if(Tcl_Init(swpl_tk_interp)!=TCL_OK){Tcl_DeleteInterp(swpl_tk_interp);swpl_tk_interp=NULL;return 0;}
  if(Tk_Init(swpl_tk_interp)!=TCL_OK){Tcl_DeleteInterp(swpl_tk_interp);swpl_tk_interp=NULL;return 0;}
  Tcl_CreateCommand(swpl_tk_interp,"__swpl_event",swpl_tk_event_proc,NULL,NULL);
  swpl_tk_ok=1;
  return 1;
}
int64_t swpl_tk_eval(int64_t script_id){
  const char *script=swpl_string_lookup(script_id);
  if(!script){swpl_exception_raise_named("ValueError","invalid string identifier in tk_eval");return -1;}
  if(!swpl_tk_ok&&!swpl_tk_init()){swpl_exception_raise_named("RuntimeError","Tk is unavailable (no display, or SWPL was built without libtk/libtcl)");return -1;}
  int rc=Tcl_Eval(swpl_tk_interp,script);
  const char *result=Tcl_GetStringResult(swpl_tk_interp);
  if(rc!=TCL_OK){
    const char *info=Tcl_GetVar(swpl_tk_interp,"errorInfo",TCL_GLOBAL_ONLY);
    char message[2048];
    (void)snprintf(message,sizeof(message),"%s\n%s",result&&*result?result:"Tcl error",info&&*info?info:"");
    swpl_exception_raise_named("RuntimeError",message);
    return -1;
  }
  return swpl_string_store_owned(strdup(result?result:""));
}
void swpl_tk_mainloop(void){
  if(!swpl_tk_ok&&!swpl_tk_init()){swpl_exception_raise_named("RuntimeError","Tk is unavailable (no display, or SWPL was built without libtk/libtcl)");return;}
  Tk_MainLoop();
}
void swpl_tk_update(void){
  if(!swpl_tk_ok)return;
  while(Tk_DoOneEvent(TCL_DONT_WAIT)){}
}
int64_t swpl_tk_register_widget(int64_t path_id,int64_t object_bits){
  const char *path=swpl_string_lookup(path_id);
  if(!path){swpl_exception_raise_named("ValueError","invalid widget path in tk_register_widget");return 0;}
  SwplObject *obj=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)object_bits);
  if(!obj){
    SwplAnyValue *boxed=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)object_bits);
    if(boxed&&boxed->tag==SWPL_ANY_OBJECT)obj=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)boxed->payload);
  }
  if(!obj){swpl_exception_raise_named("TypeError","tk_register_widget expects a SWPL widget object");return 0;}
  for(size_t i=0;i<swpl_tk_widgets_len;i++){
    if(strcmp(swpl_tk_widgets[i].path,path)==0){
      if(swpl_tk_widgets[i].obj&&swpl_tk_widgets[i].obj->ref_count)swpl_tk_widgets[i].obj->ref_count--;
      swpl_tk_widgets[i].obj=swpl_object_retain(obj);
      return 1;
    }
  }
  if(swpl_tk_widgets_len==swpl_tk_widgets_cap){
    size_t next_cap=swpl_tk_widgets_cap?swpl_tk_widgets_cap*2:32;
    SwplTkWidgetEntry *grown=(SwplTkWidgetEntry*)realloc(swpl_tk_widgets,next_cap*sizeof(*grown));
    if(!grown){swpl_exception_raise_named("MemoryError","unable to grow Tk widget registry");return 0;}
    swpl_tk_widgets=grown;swpl_tk_widgets_cap=next_cap;
  }
  swpl_tk_widgets[swpl_tk_widgets_len].path=strdup(path);
  swpl_tk_widgets[swpl_tk_widgets_len].obj=swpl_object_retain(obj);
  swpl_tk_widgets_len++;
  return 1;
}
int64_t swpl_tk_unregister_widget(int64_t path_id){
  const char *path=swpl_string_lookup(path_id);
  if(!path)return 0;
  for(size_t i=0;i<swpl_tk_widgets_len;i++){
    if(strcmp(swpl_tk_widgets[i].path,path)==0){
      if(swpl_tk_widgets[i].obj&&swpl_tk_widgets[i].obj->ref_count)swpl_tk_widgets[i].obj->ref_count--;
      free(swpl_tk_widgets[i].path);
      memmove(&swpl_tk_widgets[i],&swpl_tk_widgets[i+1],(swpl_tk_widgets_len-i-1)*sizeof(*swpl_tk_widgets));
      swpl_tk_widgets_len--;
      return 1;
    }
  }
  return 0;
}
int64_t swpl_tk_register_callback(int64_t object_bits,int64_t method_id,int64_t arg){
  const char *method=swpl_string_lookup(method_id);
  if(!method){swpl_exception_raise_named("ValueError","invalid method name in tk_register_callback");return -1;}
  if(!swpl_tk_ok&&!swpl_tk_init()){swpl_exception_raise_named("RuntimeError","Tk is unavailable (no display, or SWPL was built without libtk/libtcl)");return -1;}
  SwplObject *obj=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)object_bits);
  if(!obj){
    SwplAnyValue *boxed=swpl_find_any_value((const void*)(uintptr_t)(uint64_t)object_bits);
    if(boxed&&boxed->tag==SWPL_ANY_OBJECT)obj=swpl_find_heap_object((const void*)(uintptr_t)(uint64_t)boxed->payload);
  }
  if(!obj){swpl_exception_raise_named("TypeError","tk_register_callback expects a SWPL object");return -1;}
  if(swpl_tk_callbacks_len==swpl_tk_callbacks_cap){
    size_t next_cap=swpl_tk_callbacks_cap?swpl_tk_callbacks_cap*2:32;
    SwplTkCallbackEntry *grown=(SwplTkCallbackEntry*)realloc(swpl_tk_callbacks,next_cap*sizeof(*grown));
    if(!grown){swpl_exception_raise_named("MemoryError","unable to grow Tk callback registry");return -1;}
    swpl_tk_callbacks=grown;swpl_tk_callbacks_cap=next_cap;
  }
  size_t index=swpl_tk_callbacks_len++;
  swpl_tk_callbacks[index].obj=swpl_object_retain(obj);
  swpl_tk_callbacks[index].method=strdup(method);
  swpl_tk_callbacks[index].arg=arg;
  char name[64];
  (void)snprintf(name,sizeof(name),"__swpl_cb%zu",index);
  Tcl_CreateCommand(swpl_tk_interp,name,swpl_tk_callback_proc,(ClientData)(uintptr_t)index,NULL);
  return swpl_string_store_owned(strdup(name));
}
#else
int64_t swpl_tk_available(void){return 0;}
int64_t swpl_tk_init(void){return 0;}
int64_t swpl_tk_eval(int64_t script_id){
  (void)script_id;
  swpl_exception_raise_named("RuntimeError","Tk is unavailable (SWPL was built without libtk/libtcl development files)");
  return -1;
}
void swpl_tk_mainloop(void){swpl_exception_raise_named("RuntimeError","Tk is unavailable (SWPL was built without libtk/libtcl development files)");}
void swpl_tk_update(void){}
int64_t swpl_tk_register_widget(int64_t path_id,int64_t object_bits){(void)path_id;(void)object_bits;return 0;}
int64_t swpl_tk_unregister_widget(int64_t path_id){(void)path_id;return 0;}
int64_t swpl_tk_register_callback(int64_t object_bits,int64_t method_id,int64_t arg){
  (void)object_bits;(void)method_id;(void)arg;
  swpl_exception_raise_named("RuntimeError","Tk is unavailable (SWPL was built without libtk/libtcl development files)");
  return -1;
}
#endif
