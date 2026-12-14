#ifndef SWPL_RUNTIME_H
#define SWPL_RUNTIME_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
#define SWPL_ABI_VERSION 5u
typedef struct SwplObject SwplObject;
typedef struct SwplAbiValue { uint32_t tag; uint32_t flags; uint64_t payload; } SwplAbiValue;
typedef struct SwplClass SwplClass;
/* Offsets may hold managed objects, registered List/Map containers, or dynamic any values. */
typedef struct SwplGcDescriptor { size_t field_count; const size_t *pointer_offsets; } SwplGcDescriptor;
typedef int64_t (*SwplMethod)(SwplObject *, const int64_t *, size_t);
typedef struct SwplVTable { size_t method_count; const char *const *method_names; const SwplMethod *methods; } SwplVTable;
struct SwplClass { uint32_t type_id; const char *name; size_t instance_size; const SwplGcDescriptor *gc; const SwplVTable *vtable; const SwplClass *base; };
/* Root slots may hold managed objects, registered List/Map containers, or dynamic any values. */
typedef struct SwplRootFrame { void **slots; size_t count; struct SwplRootFrame *previous; } SwplRootFrame;
typedef int64_t (*SwplThunk)(void *context);
uint32_t swpl_runtime_abi_version(void);
int64_t swpl_global_init(int64_t count); int64_t swpl_global_get(int64_t index); void swpl_global_set(int64_t index,int64_t value);
void swpl_print_i64(int64_t value); void swpl_print_bool(int64_t value); void swpl_print_str_id(int64_t id); void swpl_print_int_list(void *list);
void swpl_set_string(int64_t id,const char *value); int64_t swpl_string_concat_id(int64_t a,int64_t b); int64_t swpl_string_equal_id(int64_t a,int64_t b); int64_t swpl_string_compare_id(int64_t a,int64_t b); int64_t swpl_str_contains_ids(int64_t text_id,int64_t fragment_id); int64_t swpl_str_starts_with_ids(int64_t text_id,int64_t prefix_id); int64_t swpl_str_ends_with_ids(int64_t text_id,int64_t suffix_id); int64_t swpl_str_find_bytes_ids(int64_t text_id,int64_t fragment_id); void swpl_assert(int64_t condition);
void *swpl_str_split_ids(int64_t text_id,int64_t separator_id); int64_t swpl_str_join_ids(int64_t separator_id,void *parts); int64_t swpl_str_replace_ids(int64_t text_id,int64_t old_id,int64_t new_id); int64_t swpl_str_slice_ids(int64_t text_id,int64_t start,int64_t stop); int64_t swpl_slice_str_id(int64_t text_id,int64_t flags,int64_t start,int64_t stop,int64_t step); int64_t swpl_slice_list_id(int64_t list,int64_t flags,int64_t start,int64_t stop,int64_t step); int64_t swpl_slice_any_id(int64_t box,int64_t flags,int64_t start,int64_t stop,int64_t step); int64_t swpl_any_bound_value(int64_t box);
int64_t swpl_re_search(int64_t pattern_id,int64_t text_id); int64_t swpl_re_match(int64_t pattern_id,int64_t text_id); int64_t swpl_re_fullmatch(int64_t pattern_id,int64_t text_id); int64_t swpl_re_find(int64_t pattern_id,int64_t text_id); void *swpl_re_find_all(int64_t pattern_id,int64_t text_id); void *swpl_re_groups(int64_t pattern_id,int64_t text_id); int64_t swpl_re_sub(int64_t pattern_id,int64_t text_id,int64_t replacement_id); void *swpl_re_split(int64_t pattern_id,int64_t text_id); int64_t swpl_re_escape(int64_t text_id);
int64_t swpl_json_parse(int64_t text_id); int64_t swpl_json_dump(int64_t value); int64_t swpl_json_dump_indent(int64_t value,int64_t indent); int64_t swpl_json_type_of(int64_t value);
int64_t swpl_abs_i64(int64_t value); int64_t swpl_min_i64(int64_t a,int64_t b); int64_t swpl_max_i64(int64_t a,int64_t b);
int64_t swpl_floor_div_i64(int64_t a,int64_t b); int64_t swpl_floor_mod_i64(int64_t a,int64_t b);
double swpl_floor_mod_f64(double a,double b);
int64_t swpl_pow_i64(int64_t base,int64_t exponent); double swpl_pow_f64(double base,double exponent);
int64_t swpl_any_box(int64_t tag,int64_t payload); int64_t swpl_any_tag(int64_t value);
int64_t swpl_any_unbox(int64_t value,int64_t expected_tag); int64_t swpl_any_truth(int64_t value);
int64_t swpl_any_unary(int64_t value,int64_t op); int64_t swpl_any_binary(int64_t left,int64_t right,int64_t op);
int64_t swpl_input_str_id(void); int64_t swpl_str_len_id(int64_t id); int64_t swpl_str_index_id(int64_t id,int64_t index);
void swpl_print_f64(double value); double swpl_abs_f64(double x); double swpl_min_f64(double a,double b); double swpl_max_f64(double a,double b);
double swpl_sqrt_f64(double x); int64_t swpl_floor_i64_from_f64(double x); int64_t swpl_ceil_i64_from_f64(double x);
void *swpl_list_new(void); void swpl_list_push(void *list,int64_t value); int64_t swpl_list_pop(void *list); int64_t swpl_list_len(void *list); int64_t swpl_list_get(void *list,int64_t index); void swpl_list_set(void *list,int64_t index,int64_t value); void *swpl_range_list(int64_t start,int64_t end,int64_t inclusive); void *swpl_range_list_step(int64_t start,int64_t end,int64_t step); void swpl_list_mark_tuple(void *list); void *swpl_map_new(void); void swpl_map_set(void *map,int64_t key,int64_t value); int64_t swpl_map_get(void *map,int64_t key); int64_t swpl_map_contains(void *map,int64_t key); int64_t swpl_map_remove(void *map,int64_t key); void swpl_map_set_str(void *map,int64_t key_id,int64_t value); int64_t swpl_map_get_str(void *map,int64_t key_id); int64_t swpl_map_contains_str(void *map,int64_t key_id); int64_t swpl_map_remove_str(void *map,int64_t key_id); int64_t swpl_map_len(void *map); int64_t swpl_map_key_at(void *map,int64_t index);
char *swpl_input_line(void); int64_t swpl_len(const char *value);
int64_t swpl_read_text_id(int64_t path_id); int64_t swpl_write_text_ids(int64_t path_id,int64_t text_id);
void *swpl_file_read_bytes_ids(int64_t path_id); int64_t swpl_file_write_bytes_ids(int64_t path_id,void *data);
int64_t swpl_append_text_ids(int64_t path_id,int64_t text_id); int64_t swpl_file_exists_id(int64_t path_id);
int64_t swpl_file_open_ids(int64_t path_id,int64_t mode_id); int64_t swpl_file_read(int64_t handle,int64_t count);
int64_t swpl_file_readline(int64_t handle); int64_t swpl_file_write(int64_t handle,int64_t text_id);
int64_t swpl_file_seek(int64_t handle,int64_t offset,int64_t whence); int64_t swpl_file_tell(int64_t handle);
int64_t swpl_file_flush(int64_t handle); int64_t swpl_file_close(int64_t handle);
int64_t swpl_tcp_connect_ids(int64_t host_id,int64_t port); int64_t swpl_tcp_listen_ids(int64_t host_id,int64_t port);
int64_t swpl_tcp_connect_timeout_ids(int64_t host_id,int64_t port,int64_t timeout_ms);
int64_t swpl_tcp_accept(int64_t handle); int64_t swpl_tcp_send(int64_t handle,int64_t text_id);
int64_t swpl_tcp_recv(int64_t handle,int64_t count); int64_t swpl_tcp_local_port(int64_t handle);
int64_t swpl_tcp_close(int64_t handle);
int64_t swpl_tcp_send_bytes(int64_t handle,void *bytes); void *swpl_tcp_recv_bytes(int64_t handle,int64_t count);
int64_t swpl_tcp_set_timeout(int64_t handle,int64_t read_ms,int64_t write_ms);
int64_t swpl_udp_bind_ids(int64_t host_id,int64_t port);
int64_t swpl_udp_send_to(int64_t handle,int64_t host_id,int64_t port,void *bytes);
void *swpl_udp_recv_from(int64_t handle,int64_t count);
int64_t swpl_udp_peer_host_id(int64_t handle); int64_t swpl_udp_peer_port(int64_t handle);
int64_t swpl_tls_connect_ids(int64_t host_id,int64_t port,int64_t ca_file_id,int64_t timeout_ms);
int64_t swpl_ws_connect_ids(int64_t url_id,int64_t headers_id,int64_t timeout_ms,int64_t ca_file_id);
int64_t swpl_ws_accept(int64_t listener,int64_t timeout_ms);
int64_t swpl_ws_send_text(int64_t ws,int64_t text_id);
int64_t swpl_ws_send_bytes(int64_t ws,void *bytes);
int64_t swpl_ws_send_ping(int64_t ws,void *bytes);
int64_t swpl_ws_send_pong(int64_t ws,void *bytes);
int64_t swpl_ws_poll(int64_t ws,int64_t timeout_ms);
int64_t swpl_ws_recv_text(int64_t ws);
void *swpl_ws_recv_bytes(int64_t ws);
int64_t swpl_ws_close_ids(int64_t ws,int64_t code,int64_t reason_id);
int64_t swpl_ws_is_closed(int64_t ws);
int64_t swpl_ws_last_close_code(int64_t ws);
int64_t swpl_ws_accept_key_id(int64_t key_id);
void *swpl_http_request_ids(int64_t method_id,int64_t url_id,void *body,int64_t timeout_ms,int64_t ca_file_id);
int64_t swpl_bytes_to_str(void *data); void *swpl_str_to_bytes(int64_t text_id); int64_t swpl_bytes_to_str_lossy(void *data);
int64_t swpl_remove_file_id(int64_t path_id); int64_t swpl_file_size_id(int64_t path_id); int64_t swpl_is_dir_id(int64_t path_id); int64_t swpl_copy_file_ids(int64_t source_id,int64_t target_id); int64_t swpl_env_get_id(int64_t name_id);
int64_t swpl_env_set_ids(int64_t name_id,int64_t value_id); int64_t swpl_env_exists_id(int64_t name_id); int64_t swpl_env_unset_id(int64_t name_id);
int64_t swpl_os_system_id(int64_t command_id); int64_t swpl_os_popen_id(int64_t command_id); int64_t swpl_os_popen_exit(void);
/* FFI helpers backing `extern fn` marshaling and the `ffi_*` builtins.
   Pointers cross the boundary as int64_t addresses (0 == NULL). */
const char *swpl_ffi_cstr(int64_t id); int64_t swpl_ffi_intern(const char *value);
int64_t swpl_ffi_null(void); int64_t swpl_ffi_cast(int64_t value);
int64_t swpl_ffi_alloc_int(int64_t value); int64_t swpl_ffi_alloc_ptr(int64_t value); int64_t swpl_ffi_alloc_bytes(int64_t count); void swpl_ffi_free(int64_t ptr);
int64_t swpl_ffi_load_int(int64_t ptr); void swpl_ffi_store_int(int64_t ptr,int64_t value);
int64_t swpl_ffi_load_ptr(int64_t ptr); void swpl_ffi_store_ptr(int64_t ptr,int64_t value);
int64_t swpl_ffi_read_cstr(int64_t ptr); void swpl_ffi_write_cstr(int64_t ptr,int64_t text_id);
/* Shell-free argv process execution (fork/execvp on POSIX). */
int64_t swpl_os_exec_argv(void *argv); int64_t swpl_os_popen_argv(void *argv); int64_t swpl_os_spawn_argv(void *argv);
int64_t swpl_os_process_read_line(int64_t handle); int64_t swpl_os_process_write(int64_t handle,int64_t text_id);
int64_t swpl_os_process_wait(int64_t handle); int64_t swpl_os_process_kill(int64_t handle);
int64_t swpl_os_getcwd_id(void); int64_t swpl_os_getpid(void); int64_t swpl_os_mkdir_id(int64_t path_id); int64_t swpl_os_chdir_id(int64_t path_id); int64_t swpl_os_rmdir_id(int64_t path_id); int64_t swpl_os_rename_ids(int64_t old_id,int64_t new_id);
int64_t swpl_time_unix_ns(void); int64_t swpl_time_monotonic_ns(void); int64_t swpl_time_sleep_ms(int64_t milliseconds);
int64_t swpl_int_to_str_id(int64_t value); int64_t swpl_float_to_str_id(double value); int64_t swpl_str_to_int_id(int64_t text_id); double swpl_str_to_float(int64_t text_id); int64_t swpl_str_to_int_base_id(int64_t text_id,int64_t base); int64_t swpl_any_to_int_base_id(int64_t value,int64_t base);
int64_t swpl_input_prompt_id(int64_t prompt_id);
double swpl_time_unix_s(void); double swpl_time_monotonic_s(void); void *swpl_time_local_parts(int64_t epoch_seconds); void *swpl_time_gmtime_parts(int64_t epoch_seconds); int64_t swpl_time_mktime(int64_t year,int64_t month,int64_t day,int64_t hour,int64_t minute,int64_t second);
int64_t swpl_time_local_zone_name(int64_t epoch_seconds); int64_t swpl_time_local_gmtoff(int64_t epoch_seconds); int64_t swpl_time_local_isdst(int64_t epoch_seconds); void *swpl_time_tz_names(void); int64_t swpl_time_clock_settime_ns(int64_t clock_id,int64_t ns); int64_t swpl_time_pthread_getcpuclockid(int64_t thread_id);
void *swpl_os_listdir_id(int64_t path_id);
void swpl_random_seed(int64_t seed); int64_t swpl_random_int_range(int64_t low,int64_t high); double swpl_random_float(void);
int64_t swpl_base64_encode(void *data); void *swpl_base64_decode(int64_t text_id);
void *swpl_crypto_hash_id(int64_t algo_id,void *data); void *swpl_crypto_hmac_id(int64_t algo_id,void *key_data,void *msg_data);
void *swpl_crypto_random_bytes(int64_t count); int64_t swpl_crypto_compare_digest(void *a_data,void *b_data);
int64_t swpl_fernet_generate_key_id(void); void *swpl_fernet_encrypt_id(int64_t key_id,void *plain_data);
void *swpl_fernet_encrypt_at_id(int64_t key_id,void *plain_data,int64_t timestamp,void *iv_data);
void *swpl_fernet_decrypt_id(int64_t key_id,void *token_data,int64_t ttl);
void *swpl_fernet_decrypt_at_id(int64_t key_id,void *token_data,int64_t ttl,int64_t now_value);
double swpl_sin_f64(double x); double swpl_cos_f64(double x); double swpl_tan_f64(double x); double swpl_asin_f64(double x); double swpl_acos_f64(double x); double swpl_atan_f64(double x); double swpl_atan2_f64(double y,double x);
double swpl_sinh_f64(double x); double swpl_cosh_f64(double x); double swpl_tanh_f64(double x); double swpl_exp_f64(double x); double swpl_log_f64(double x); double swpl_log10_f64(double x); double swpl_log2_f64(double x); double swpl_math_pow_f64(double base,double exponent);
void *swpl_http_request_bytes_h(int64_t method_id,int64_t url_id,void *body,int64_t timeout_ms,int64_t ca_file_id,int64_t headers_id);
/* libcurl-backed request: http_version 0=auto (HTTP/2, HTTP/1.1 fallback),
 * 1=HTTP/1.1, 2=HTTP/2, 3=HTTP/3 (fallback to HTTP/2/1.1). Returns the raw
 * response (status line + headers + body) like the HTTP/1.1 builtin. */
void *swpl_http_request_bytes_hv(int64_t method_id,int64_t url_id,void *body,int64_t timeout_ms,int64_t ca_file_id,int64_t headers_id,int64_t http_version);
/* Python-basics batch: chr/ord/round, conversions, list helpers, exit. */
int64_t swpl_chr_id(int64_t codepoint); int64_t swpl_ord_id(int64_t text_id); double swpl_round_f64(double value);
int64_t swpl_bool_to_str_id(int64_t value); int64_t swpl_any_to_py_str_id(int64_t value);
int64_t swpl_any_to_int_id(int64_t value); int64_t swpl_any_to_float_bits(int64_t value);
int64_t swpl_int_to_float_bits(int64_t value); int64_t swpl_float_to_int_i64(double value);
int64_t swpl_nonzero_i64(int64_t value); int64_t swpl_float_truth_f64(double value);
int64_t swpl_str_truth_id(int64_t text_id); int64_t swpl_list_truth(void *list); int64_t swpl_map_truth(void *map);
int64_t swpl_i64_identity(int64_t value); int64_t swpl_str_id_identity(int64_t value);
void *swpl_list_sorted_int(void *list); void *swpl_list_sorted_f64(void *list); void *swpl_list_sorted_str(void *list); void *swpl_list_sorted_any(void *list);
void *swpl_list_reversed(void *list); int64_t swpl_str_reversed_id(int64_t text_id);
int64_t swpl_list_sum_int(void *list); double swpl_list_sum_f64(void *list); int64_t swpl_list_sum_any(void *list);
int64_t swpl_list_min_int(void *list); int64_t swpl_list_max_int(void *list);
double swpl_list_min_f64(void *list); double swpl_list_max_f64(void *list);
int64_t swpl_list_min_str(void *list); int64_t swpl_list_max_str(void *list);
int64_t swpl_list_min_any(void *list); int64_t swpl_list_max_any(void *list);
void *swpl_str_to_char_list(int64_t text_id); int64_t swpl_sys_exit(int64_t code);
/* Python-builtins batch 2. */
int64_t swpl_int_hex_id(int64_t v); int64_t swpl_int_hex_upper_id(int64_t v); int64_t swpl_int_oct_id(int64_t v); int64_t swpl_int_bin_id(int64_t v);
int64_t swpl_f64_bits(double d); int64_t swpl_hash_i64(int64_t v); int64_t swpl_hash_str_id(int64_t id); int64_t swpl_hash_f64_bits(int64_t bits); int64_t swpl_hash_any(int64_t value);
int64_t swpl_repr_str_id(int64_t id,int64_t ascii_flag); int64_t swpl_repr_any(int64_t value); int64_t swpl_ascii_any(int64_t value);
int64_t swpl_list_repr_int(void *list); int64_t swpl_list_repr_str(void *list); int64_t swpl_list_repr_f64(void *list); int64_t swpl_list_repr_bool(void *list);
int64_t swpl_list_repr_str_ascii(void *list); int64_t swpl_list_repr_nested_mode(void *outer,int64_t inner_mode,int64_t ascii_flag); int64_t swpl_map_repr_mode(void *map,int64_t value_mode,int64_t ascii_flag);
int64_t swpl_any_type_name_id(int64_t value); int64_t swpl_any_isinstance_name(int64_t value,int64_t name_id); int64_t swpl_object_isinstance_name(int64_t object_value,int64_t name_id);
int64_t swpl_pow_int(int64_t base,int64_t exponent); int64_t swpl_pow_mod(int64_t base,int64_t exponent,int64_t modulus);
int64_t swpl_pow_any(int64_t a,int64_t b); int64_t swpl_pow_mod_any(int64_t a,int64_t b,int64_t m); int64_t swpl_pow_int_any(int64_t base,int64_t exponent); int64_t swpl_round_any(int64_t value);
void *swpl_divmod_int(int64_t a,int64_t b); void *swpl_divmod_f64(double a,double b); void *swpl_divmod_any(int64_t a,int64_t b);
int64_t swpl_list_all_any_mode(void *list,int64_t mode); int64_t swpl_list_any_any_mode(void *list,int64_t mode);
void *swpl_enumerate_list(void *list,int64_t mode,int64_t start); void *swpl_zip_lists(void *a,void *b,int64_t mode_a,int64_t mode_b,int64_t strict);
void *swpl_bytes_from_int(int64_t n); void *swpl_bytes_from_list(void *list); void *swpl_bytes_from_str_id(int64_t id);
void *swpl_set_from_list(void *list,int64_t mode); void *swpl_dict_copy_typed(void *map,int64_t value_mode);
int64_t swpl_any_callable(int64_t value); int64_t swpl_object_callable(int64_t object_value);
int64_t swpl_any_id(int64_t value); void *swpl_bytes_from_any(int64_t value);
int64_t swpl_int_hex_id(int64_t v); int64_t swpl_int_oct_id(int64_t v); int64_t swpl_int_bin_id(int64_t v);
int64_t swpl_gc_collect_count(void); int64_t swpl_breakpoint(void);
double swpl_round_ndigits_f64(double v,int64_t nd); int64_t swpl_round_ndigits_int(int64_t v,int64_t nd); int64_t swpl_round_ndigits_any(int64_t value,int64_t nd);
void swpl_print_str_no_nl(int64_t id); void swpl_print_newline(void);
int64_t swpl_repr_str_plain(int64_t id); int64_t swpl_ascii_str_id(int64_t id);
int64_t swpl_list_all_any(void *list); int64_t swpl_list_any_any(void *list);
void *swpl_enumerate_any(void *list,int64_t start); void *swpl_zip_any(void *a,void *b,int64_t strict);
void *swpl_set_any(void *list); void *swpl_any_unbox_map(int64_t value); void *swpl_dict_copy_any(int64_t value);
int64_t swpl_str_upper_id(int64_t id); int64_t swpl_str_lower_id(int64_t id); int64_t swpl_str_title_id(int64_t id); int64_t swpl_str_capitalize_id(int64_t id);
int64_t swpl_str_strip_id(int64_t id); int64_t swpl_str_lstrip_id(int64_t id); int64_t swpl_str_rstrip_id(int64_t id);
int64_t swpl_str_strip_chars_id(int64_t id,int64_t chars); int64_t swpl_str_lstrip_chars_id(int64_t id,int64_t chars); int64_t swpl_str_rstrip_chars_id(int64_t id,int64_t chars);
void *swpl_str_split_ws_id(int64_t id,int64_t maxsplit); void *swpl_str_rsplit_ws_id(int64_t id,int64_t maxsplit);
void *swpl_str_split_max_id(int64_t id,int64_t sep_id,int64_t maxsplit); void *swpl_str_rsplit_sep_id(int64_t id,int64_t sep_id,int64_t maxsplit);
void *swpl_str_splitlines_id(int64_t id,int64_t keepends);
int64_t swpl_str_find_id(int64_t id,int64_t sub,int64_t start,int64_t end); int64_t swpl_str_rfind_id(int64_t id,int64_t sub,int64_t start,int64_t end);
int64_t swpl_str_sub_index_id(int64_t id,int64_t sub,int64_t start,int64_t end); int64_t swpl_str_sub_rindex_id(int64_t id,int64_t sub,int64_t start,int64_t end);
int64_t swpl_str_count_id(int64_t id,int64_t sub,int64_t start,int64_t end);
int64_t swpl_str_starts_with_list_id(int64_t id,void *parts,int64_t mode); int64_t swpl_str_ends_with_list_id(int64_t id,void *parts,int64_t mode);
int64_t swpl_str_removeprefix_id(int64_t id,int64_t prefix_id); int64_t swpl_str_removesuffix_id(int64_t id,int64_t suffix_id);
int64_t swpl_str_replace_count_ids(int64_t id,int64_t old_id,int64_t new_id,int64_t count);
void *swpl_list_copy_raw(void *list); void swpl_list_extend_raw(void *dst,void *src); void *swpl_list_concat_raw(void *a,void *b); void *swpl_map_merge_raw(void *a,void *b);
void swpl_map_update_mode(void *dst,void *src,int64_t mode,int64_t src_tag,int64_t dst_tag); void swpl_list_extend_mode(void *dst,void *src,int64_t mode,int64_t src_tag,int64_t dst_tag);
int64_t swpl_list_pop_at(void *list,int64_t index); void swpl_list_insert_at(void *list,int64_t index,int64_t value);
int64_t swpl_list_remove_raw(void *list,int64_t value,int64_t mode); int64_t swpl_list_index_raw(void *list,int64_t value,int64_t mode,int64_t start,int64_t stop);
int64_t swpl_list_count_raw(void *list,int64_t value,int64_t mode); void swpl_list_clear_raw(void *list);
void swpl_list_reverse_inplace(void *list); void swpl_list_sort_inplace(void *list,int64_t mode,int64_t reverse);
int64_t swpl_str_format_any_list(int64_t fmt_id,void *args,void *kwargs);
int64_t swpl_str_swapcase_id(int64_t id); int64_t swpl_str_justify_id(int64_t id,int64_t width,int64_t fill_id,int64_t mode);
int64_t swpl_str_expandtabs_id(int64_t id,int64_t tabsize); int64_t swpl_str_pred_id(int64_t id,int64_t code);
void *swpl_str_partition_id(int64_t id,int64_t sep_id,int64_t reverse);
int64_t swpl_str_translate_id(int64_t id,void *map,int64_t mode); void *swpl_str_maketrans_id(int64_t from_id,int64_t to_id,int64_t del_id); void *swpl_str_maketrans_map_id(void *map,int64_t mode);
int64_t swpl_str_format_map_id(int64_t fmt_id,void *map,int64_t value_mode);
int64_t swpl_map_get_or(void *map,int64_t key,int64_t fallback); int64_t swpl_map_get_or_str(void *map,int64_t key,int64_t fallback);
int64_t swpl_map_pop_or(void *map,int64_t key,int64_t fallback); int64_t swpl_map_pop_or_str(void *map,int64_t key,int64_t fallback);
int64_t swpl_map_setdefault(void *map,int64_t key,int64_t fallback); int64_t swpl_map_setdefault_str(void *map,int64_t key,int64_t fallback);
void swpl_map_clear(void *map); void *swpl_map_copy_raw(void *map);
void *swpl_map_keys_list(void *map); void *swpl_map_values_list(void *map);
void *swpl_map_items_list(void *map,int64_t key_mode,int64_t value_mode); void *swpl_map_popitem_list(void *map,int64_t key_mode,int64_t value_mode);
void *swpl_map_fromkeys_list(void *keys,int64_t value,int64_t key_mode);
int64_t swpl_percent_format_list(int64_t fmt_id,void *container,int64_t mode); int64_t swpl_percent_format_any(int64_t fmt_id,int64_t value);
int64_t swpl_format_i64(int64_t v,int64_t spec_id); int64_t swpl_format_f64(double v,int64_t spec_id);
int64_t swpl_format_str_id(int64_t text_id,int64_t spec_id); int64_t swpl_format_bool(int64_t v,int64_t spec_id); int64_t swpl_format_any(int64_t value,int64_t spec_id);
void swpl_sys_init(int argc,char **argv); void swpl_sys_set_version(const char *version); int64_t swpl_sys_argc(void); int64_t swpl_sys_argv_id(int64_t index); int64_t swpl_sys_platform_id(void); int64_t swpl_sys_version_id(void);
void swpl_gc_push_frame(SwplRootFrame *frame,void **slots,size_t count); void swpl_gc_pop_frame(SwplRootFrame *frame);
SwplObject *swpl_object_alloc(const SwplClass *klass); void *swpl_object_payload(SwplObject *object);
/* Runtime-owned class metadata supports object files that register descriptors
 * during module initialization instead of requiring C static initializers. */
const SwplClass *swpl_class_register(uint32_t type_id,const char *name,uint32_t base_type_id,size_t instance_size,const size_t *pointer_offsets,size_t pointer_count,const char *const *method_names,const SwplMethod *methods,size_t method_count);
SwplObject *swpl_object_new(uint32_t type_id);
SwplObject *swpl_object_new_by_name_id(int64_t class_name_id);
int64_t swpl_object_is_instance_of_name_id(SwplObject *object,int64_t class_name_id);
/* Explicit ownership API. New objects start with one owned reference. */
SwplObject *swpl_object_retain(SwplObject *object); void swpl_object_release(SwplObject *object); size_t swpl_object_ref_count(const SwplObject *object);
 int64_t swpl_object_field_get(SwplObject *object,size_t offset); void swpl_object_field_set(SwplObject *object,size_t offset,int64_t value); const SwplClass *swpl_object_class(SwplObject *object); int64_t swpl_object_is_a(SwplObject *object,const SwplClass *klass);
void swpl_gc_collect(void); size_t swpl_gc_live_objects(void);
int64_t swpl_object_call(SwplObject *object,const char *method,const int64_t *args,size_t argc);
int64_t swpl_object_call_id(SwplObject *object,int64_t method_name_id,const int64_t *args,size_t argc);
/* Callable objects (bound methods / lambdas / nested fns) and dynamic
 * `any` member access. Tag 10 for return registrations means the
 * declared result is `any` (already boxed); field tag 0 likewise. */
int64_t swpl_callable_new(int64_t context,int64_t function);
int64_t swpl_callable_new_m(int64_t context,int64_t function,int64_t method_code);
int64_t swpl_callable_method_code(int64_t value);
int64_t swpl_callable_is(int64_t value);
int64_t swpl_callable_fn(int64_t value);
int64_t swpl_callable_ctx(int64_t value);
void swpl_class_field_register(const char *class_name,const char *field_name,int64_t offset,int64_t tag);
int64_t swpl_any_member_get(int64_t receiver,int64_t field_id);
int64_t swpl_any_member_set(int64_t receiver,int64_t field_id,int64_t value);
int64_t swpl_any_payload(int64_t value);
void swpl_method_return_register(const char *class_name,const char *method_name,int64_t tag);
int64_t swpl_box_by_tag(int64_t tag,int64_t raw);
int64_t swpl_object_call_id_any(SwplObject *object,int64_t method_name_id,const int64_t *args,size_t argc);
void swpl_function_return_register(int64_t fn,int64_t tag);
int64_t swpl_function_return_tag(int64_t fn);
void swpl_function_param_register(int64_t fn,int64_t mask);
int64_t swpl_function_param_mask(int64_t fn);
void swpl_method_param_register(const char *class_name,const char *method_name,int64_t mask);
int64_t swpl_object_method_param_mask(int64_t receiver,int64_t method_name_id);
/* Native exception state: first raise wins until caught/cleared. IDs refer to the SWPL string table. */
void swpl_exception_raise(int64_t type_id,int64_t message_id); void swpl_exception_raise_named(const char *type,const char *message); int64_t swpl_exception_pending(void);
int64_t swpl_exception_type(void); int64_t swpl_exception_message(void);
int64_t swpl_exception_matches(int64_t type_id); void swpl_exception_clear(void); void swpl_exception_restore_if_clear(int64_t type_id,int64_t message_id); int swpl_exception_report(void);
/* Machine-stack exception boundary for generated SWPL thunks. */
int swpl_exception_invoke(SwplThunk thunk,void *context,int64_t *result);
/* Stackful cooperative coroutines backing `async fn` / `await`. Handles are small integer ids. */
int64_t swpl_coro_create(int64_t entry_bits,int64_t nargs);
void swpl_coro_set_arg(int64_t coro_id,int64_t index,int64_t value);
int64_t swpl_coro_args(int64_t coro_id);
void swpl_coro_finish(int64_t coro_id,int64_t result_bits);
int64_t swpl_coro_await(int64_t coro_id);
int64_t swpl_coro_done(int64_t coro_id);
int64_t swpl_coro_yield(void);
#ifdef __cplusplus
}
#endif
#endif
