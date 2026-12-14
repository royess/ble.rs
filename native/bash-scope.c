/* Adapter to ordinary variables and functions owned by the running Bash. */
#include "config.h"
#include "builtins.h"
#include "variables.h"
#include "shell.h"
#include "builtins/common.h"
#include <string.h>
#include <stdio.h>
#include <limits.h>
#include <stdint.h>
#include <stdbool.h>
#include <regex.h>
#include <stdlib.h>
#include <errno.h>

/* These Bash functions are exported by shells with loadable builtins.
   Some distributions omit trap.h from their loadable development headers. */
extern int decode_signal(char *, int);
extern int signal_is_trapped(int);

#if defined(BLE_RUST_TEXT) && defined(HANDLE_MULTIBYTE)
#define BLE_SCOPE_TEXT 1
#if OPTIMIZE_SEQUENTIAL_ARRAY_ASSIGNMENT || defined(ALT_ARRAY_IMPLEMENTATION)
#define BLE_SCOPE_ARRAYS 1
#endif
#include <langinfo.h>
#include <locale.h>
#include "version.h"
extern int locale_mb_cur_max;
extern const char *ble_utf8_tail(const char *, size_t);

extern const char *ble_utf8_word(const char *, size_t, size_t, size_t *);

static int decimal_offset(const char *number, long *offset) {
  if (!number || !*number || (*number == '0' && number[1]) ||
      strspn(number, "0123456789") != strlen(number)) return 0;
  errno = 0;
  *offset = strtol(number, NULL, 10);
  return errno != ERANGE;
}

static int local_scalar(SHELL_VAR *var) {
  return var && var->attributes == att_local && var->value && !var->dynamic_value && !var->assign_func;
}

/* Expanding either setting here would introduce a new observable getter. */
static int plain_setting(const char *name, const char *expected) {
  SHELL_VAR *v = var_lookup(name, shell_variables);
  return v && !(v->attributes & ~(att_local | att_exported | att_readonly)) &&
         v->value && !v->dynamic_value && !v->assign_func && !strcmp(v->value, expected);
}

static int copy_word_slice(SHELL_VAR *src, SHELL_VAR *dst, long start, long span) {
  size_t len;
  const char *word = ble_utf8_word(src->value, (size_t)start, (size_t)span, &len);
  if (!word) return 1;
  char *copy = malloc(len + 1);
  if (!copy) return 1;
  memcpy(copy, word, len);
  copy[len] = 0;
  int ok = bind_variable_value(dst, copy, 0) != NULL;
  free(copy);
  return !ok;
}

/* Inspect the live source and range without running Bash's arithmetic evaluator
   or a dynamic getter. Unsupported bindings keep the original local assignment. */
static int word_slice(WORD_LIST *args) {
  if (!args || !args->word || args->next || locale_mb_cur_max <= 1 ||
      strcmp(nl_langinfo(CODESET), "UTF-8")) return 1;
  int bounds = !strcmp(args->word->word, "bounds");
  if (!bounds && strcmp(args->word->word, "node")) return 1;
  SHELL_VAR *src = var_lookup("text", shell_variables);
  SHELL_VAR *dst = var_lookup("_ble_local_word_slice", shell_variables);
  SHELL_VAR *a = var_lookup(bounds ? "p0" : "wbeg", shell_variables);
  SHELL_VAR *b = var_lookup(bounds ? "p1" : "wlen", shell_variables);
  /* The node painter also expands wend before assigning the word. */
  if (!bounds && !local_scalar(var_lookup("wend", shell_variables))) return 1;
  long start, span;
  if (!local_scalar(src) || !local_scalar(a) || !local_scalar(b) ||
      !dst || !local_p(dst) || dst->context != src->context ||
      (dst->attributes & ~(att_local | att_invisible)) || dst->dynamic_value || dst->assign_func ||
      !decimal_offset(a->value, &start) || !decimal_offset(b->value, &span)) return 1;
  if (bounds) {
    if (span < start) return 1;
    span -= start;
  }
  return copy_word_slice(src, dst, start, span);
}

static int ordinary_name(const char *name);

/* The lexer and delimiter checks use character offsets into the current
   parser text. A hook may have changed the buffer since the last lookup. */
static int parse_slice(WORD_LIST *args) {
  if (!args || !args->word || args->next || locale_mb_cur_max <= 1 ||
      strcmp(nl_langinfo(CODESET), "UTF-8") || !plain_setting("bleopt_native_backend", "auto") ||
      !plain_setting("_ble_syntax_scope_status", "ready") || !plain_setting("native", "1")) return 1;
  SHELL_VAR *src = var_lookup("text", shell_variables);
  SHELL_VAR *dst = var_lookup("_ble_local_parser_token", shell_variables);
  if (!local_scalar(src) || !local_scalar(dst) || src->context != dst->context) return 1;

  const char *mode = args->word->word;
  if (!strcmp(mode, "reference") || !strcmp(mode, "operator")) {
    int reference = !strcmp(mode, "reference");
    SHELL_VAR *offset = var_lookup(reference ? "off" : "__ble_after", shell_variables);
    long start, span = 2;
    if (!local_scalar(offset) || !decimal_offset(offset->value, &start)) return 1;
    if (reference) {
      SHELL_VAR *name = var_lookup("name", shell_variables);
      if (!local_scalar(name) || !ordinary_name(name->value)) return 1;
      span = strlen(name->value);
    }
    return copy_word_slice(src, dst, start, span);
  }
  int completed = !strcmp(mode, "completed");
  SHELL_VAR *index = var_lookup(completed ? "wbegin" : "i", shell_variables);
  long start, span = 2;
  if (!local_scalar(index) || !decimal_offset(index->value, &start)) return 1;
  if (strcmp(mode, "delimiter")) {
    SHELL_VAR *length = var_lookup(completed ? "wlen" : "len", shell_variables);
    if (!local_scalar(length) || !decimal_offset(length->value, &span)) return 1;
    if (!strcmp(mode, "operand")) {
      SHELL_VAR *kind = var_lookup("kind", shell_variables);
      if (!local_scalar(kind)) return 1;
      int skip;
      if (!strcmp(kind->value, "a")) skip = 0;
      else if (!strcmp(kind->value, "v")) skip = 1;
      else if (!strcmp(kind->value, "r")) skip = 2;
      else return 1;
      if (span < skip || start > LONG_MAX - skip) return 1;
      start += skip;
      span -= skip;
    } else if (!completed && strcmp(mode, "word")) return 1;
  }
  return copy_word_slice(src, dst, start, span);
}

/* find-rhs receives the word bounds from the painter, which may have
   already extracted it. Compare with the live source before reusing it;
   a callback is free to replace either value or their scope. */
static int same_source_word(WORD_LIST *args) {
  if (args || locale_mb_cur_max <= 1 || strcmp(nl_langinfo(CODESET), "UTF-8") || find_function("local") ||
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready") ||
      !plain_setting("ble_highlight_native_slice", "1")) return 1;
  SHELL_VAR *text = var_lookup("text", shell_variables), *word = var_lookup("wtxt", shell_variables);
  SHELL_VAR *begin = var_lookup("wbeg", shell_variables), *len = var_lookup("wlen", shell_variables);
  long offset, count;
  SHELL_VAR *source = var_lookup("_ble_syntax_text", shell_variables);
  if (!local_scalar(text) || text->context == variable_context || !source || !source->value ||
      source->dynamic_value || source->assign_func || (source->attributes & ~(att_local | att_exported | att_readonly)) ||
      strcmp(text->value, source->value) || !local_scalar(word) || !local_scalar(begin) || !local_scalar(len) ||
      begin->context != variable_context || len->context != variable_context ||
      !decimal_offset(begin->value, &offset) || !decimal_offset(len->value, &count)) return 1;
  size_t n;
  const char *slice = ble_utf8_word(text->value, (size_t)offset, (size_t)count, &n);
  return !slice || strlen(word->value) != n || memcmp(word->value, slice, n) != 0;
}

/* The parser repeatedly takes ${text:i} before dispatching a token to
   Bash. Borrow its source directly and write only its ordinary local tail. */
static int parse_tail(WORD_LIST *args) {
  if (!args || !args->word || args->next || locale_mb_cur_max <= 1 ||
      strcmp(nl_langinfo(CODESET), "UTF-8")) return 1;
  long offset;
  const char *number = args->word->word;
  if (!strcmp(number, "resumed")) {
    SHELL_VAR *index = var_lookup("i", shell_variables), *end = var_lookup("i2", shell_variables);
    long dirty, at;
    if (!plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready") ||
        !local_scalar(index) ||
        index->context != variable_context || !local_scalar(end) || end->context != variable_context ||
        !decimal_offset(index->value, &at) || !decimal_offset(end->value, &dirty) || at < dirty) return 1;
    number = index->value;
  }
  if (!decimal_offset(number, &offset)) return 1;
  SHELL_VAR *src = var_lookup("text", shell_variables), *dst = var_lookup("tail", shell_variables);
  if (!local_scalar(src) ||
      !dst || !local_p(dst) || dst->context != variable_context ||
      (dst->attributes & ~(att_local | att_invisible)) || dst->dynamic_value || dst->assign_func ||
      (unsigned long)offset > strlen(src->value))
    return 1;
  const char *tail = ble_utf8_tail(src->value, (size_t)offset);
  return tail && bind_variable_value(dst, (char *)tail, 0) ? 0 : 1;
}
#endif

static int ordinary_name(const char *name) {
  /* Leave Bash's special names and parameters to its normal scope probe. */
  if (!(*name == '_' || (*name >= 'a' && *name <= 'z')) ||
      strspn(name, "_abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789") != strlen(name) ||
      !strcmp(name, "_") || !strcmp(name, "histchars") || !strcmp(name, "ignoreeof"))
    return 0;
  return 1;
}

static int ordinary_global(const char *name) {
  /* var_lookup neither follows namerefs nor invokes dynamic variable
     getters. Even find_global_variable_noref would run a getter here. */
  SHELL_VAR *global = var_lookup(name, global_variables);
  return global && global->context == 0 && !global->dynamic_value && !global->assign_func &&
         !nameref_p(global) && !specialvar_p(global) && !invisible_p(global) &&
         global == var_lookup(name, shell_variables);
}

/* The shell implementation clears at most nineteen local bindings before it
   must find the global. A readonly binding, nameref or unusual scope keeps
   that path: following or unsetting it can have different observable effects. */
static int absent_global_impl(const char *name, int require_shadow, int extra_attrs) {
  if (var_lookup(name, global_variables)) return 0;
  unsigned shadows = 0;
  VAR_CONTEXT *scope = shell_variables;
  for (; scope && scope != global_variables; scope = scope->down) {
    BUCKET_CONTENTS *entry = scope->table ? hash_search(name, scope->table, 0) : 0;
    if (!entry) continue;
    SHELL_VAR *var = entry->data;
    if (!vc_isfuncenv(scope) || !var || !local_p(var) || var->context != scope->scope ||
        var->dynamic_value || var->assign_func ||
        (var->attributes & ~(att_local | att_invisible | extra_attrs)) || ++shadows >= 20)
      return 0;
  }
  return scope == global_variables && (!require_shadow || shadows > 0);
}

static int absent_global(const char *name, int require_shadow) {
  return absent_global_impl(name, require_shadow, 0);
}

/* Classification may inspect both the visible value and a hidden global.
   A lookup with a user-supplied getter or a nameref must run in its actual
   parser frame. Inspect binding descriptors without evaluating their values. */
static int passive_name(const char *name) {
  if (name[0] && !name[1] && strchr("0123456789@*#?$!-", name[0])) return 1;
  if (!name[0] || strspn(name, "_abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789") != strlen(name))
    return 0;
  int global_seen = 0;
  for (VAR_CONTEXT *scope = shell_variables; scope; scope = scope->down) {
    if (scope == global_variables) global_seen = 1;
    BUCKET_CONTENTS *entry = scope->table ? hash_search(name, scope->table, 0) : 0;
    if (!entry) continue;
    SHELL_VAR *binding = entry->data;
    if (!binding || nameref_p(binding) || binding->dynamic_value || binding->assign_func)
      return 0;
  }
  return global_seen;
}

static int passive_reads(WORD_LIST *names) {
  if (!shell_variables || !global_variables) return 0;
  for (; names; names = names->next) {
    if (!names->word) return 0;
    const char *name = names->word->word;
    if (!passive_name(name)) return 0;
  }
  return 1;
}

/* The planner and painter need a small subset of the function table.
   Match the visible function names, sorting just the matches as compgen does. */
static int list_functions(const char *prefix) {
  SHELL_VAR *matches[129];
  size_t count = 0, len = strlen(prefix);
  if (!shell_functions) return 1;
  for (int slot = 0; slot < shell_functions->nbuckets; ++slot) {
    for (BUCKET_CONTENTS *entry = hash_items(slot, shell_functions); entry; entry = entry->next) {
      SHELL_VAR *fn = entry->data;
      if (!fn || invisible_p(fn) || strncmp(entry->key, prefix, len)) continue;
      /* Older Bash compgen adapters split on newlines. Leave unusual names
         and large inventories to that exact implementation. */
      if (count == 128 || strchr(entry->key, '\n')) return 1;
      matches[count++] = fn;
    }
  }
  if (!count) return 1;
  matches[count] = NULL;
  sort_variables(matches);
  for (size_t i = 0; i < count; ++i) {
    size_t size = strlen(matches[i]->name) + 1;
    if (fwrite(matches[i]->name, 1, size, stdout) != size) return 1;
  }
  return fflush(stdout) != 0;
}

#ifdef BLE_SCOPE_ARRAYS
/* Copy the value of a dense ordinary Bash array without expanding each cell to
   shell words. A bounded range may keep a short prefix and/or suffix of DST. */
static ARRAY *copyable_array(SHELL_VAR *v) {
  if (!v || !array_p(v) || v->dynamic_value || v->assign_func ||
      (v->attributes & ~(att_array | att_local))) return NULL;
  ARRAY *a = array_cell(v);
  return a && array_max_index(a) == array_num_elements(a) - 1 ? a : NULL;
}


extern const char *ble_quoted_match_subject(const char *, const char *, char [9]);
extern int mark_modified_vars, echo_command_at_execute, function_trace_mode, debugging_mode, unbound_vars_is_error;
extern int match_ignore_case, glob_ignore_case, shell_compatibility_level;

extern bool ble_shifted_position(const char *, int64_t, char [64]);

/* The cursor column has converged. Translate the remaining screen rows in
   one transaction, retaining Bash word splitting for unusual cached values. */
static int shift_layout_rows(WORD_LIST *args) {
  if (args || mark_modified_vars || echo_command_at_execute || function_trace_mode ||
      debugging_mode || unbound_vars_is_error ||
#if DEFAULT_COMPAT_LEVEL >= 50
      localvar_inherit ||
#endif
      !plain_setting("bleopt_native_backend", "auto") ||
      !plain_setting("_ble_syntax_scope_status", "ready") || !plain_setting("IFS", " \t\n"))
    return 1;
  SHELL_VAR *i = var_lookup("i", shell_variables), *length = var_lookup("iN", shell_variables);
  SHELL_VAR *dy = var_lookup("ydelta", shell_variables), *pos = var_lookup("pos", shell_variables);
  SHELL_VAR *target = var_lookup("_ble_textmap_pos", shell_variables);
  long begin, end, delta;
  if (!local_scalar(i) || !local_scalar(length) || !local_scalar(dy) ||
      i->context != variable_context || length->context != variable_context || dy->context != variable_context ||
      !pos || pos->context != variable_context || (pos->attributes & ~att_invisible) != (att_array | att_local) ||
      pos->dynamic_value || pos->assign_func || !target || target->attributes != att_array ||
      target != var_lookup("_ble_textmap_pos", global_variables) ||
      !decimal_offset(i->value, &begin) || !decimal_offset(length->value, &end) ||
      !decimal_offset(dy->value + (dy->value[0] == '-'), &delta) || end < begin || end > INT_MAX || end == LONG_MAX ||
      end - begin < 1024) return 1;
  ARRAY *old = copyable_array(target);
  if (!old || array_max_index(old) != end) return 1;
  if (dy->value[0] == '-') delta = -delta;
  ARRAY *next = array_copy(old);
  if (!next) return 1;
  char shifted[64];
  for (long k = begin + 1; k <= end; ++k) {
    const char *cell = array_reference(old, k);
    if (!cell || !ble_shifted_position(cell, delta, shifted) || array_insert(next, k, shifted) < 0) {
      array_dispose(next);
      return 1;
    }
  }
  var_setarray(target, next);
  INVALIDATE_EXPORTSTR(target);
  array_dispose(old);
  return 0;
}

/* Keep the POSIX engine used by Bash, including its subexpression
   selection rules. Rust only admits known word expressions. */
extern uint32_t ble_word_regex_slot(const char *);
static struct word_regex {
  char *pattern;
  char ctype[16], collate[16];
  regex_t regex;
} word_regexes[10];

static void clear_word_regex(struct word_regex *entry) {
  if (entry->pattern) {
    regfree(&entry->regex);
    free(entry->pattern);
    entry->pattern = NULL;
  }
}

__attribute__((destructor)) static void free_word_regexes(void) {
  for (size_t i = 0; i < sizeof(word_regexes)/sizeof(*word_regexes); ++i)
    clear_word_regex(&word_regexes[i]);
}

static regex_t *cached_word_regex(const char *pattern, const char *collate) {
  uint32_t slot = ble_word_regex_slot(pattern);
  if (!slot || slot > sizeof(word_regexes)/sizeof(*word_regexes)) return NULL;
  struct word_regex *entry = &word_regexes[slot - 1];
  char collation[sizeof(entry->collate)];
  if (strlen(collate) >= sizeof(collation)) return NULL;
  strcpy(collation, collate);
  const char *ctype = setlocale(LC_CTYPE, NULL);
  if (!ctype || strlen(ctype) >= sizeof(entry->ctype)) return NULL;
  if (entry->pattern && !strcmp(entry->pattern, pattern) &&
      !strcmp(entry->ctype, ctype) && !strcmp(entry->collate, collation))
    return &entry->regex;
  clear_word_regex(entry);
  char *copy = strdup(pattern);
  if (!copy) return NULL;
  if (regcomp(&entry->regex, copy, REG_EXTENDED)) { free(copy); return NULL; }
  strcpy(entry->ctype, ctype);
  strcpy(entry->collate, collation);
  entry->pattern = copy;
  return &entry->regex;
}

static SHELL_VAR *ordinary_rematch(void) {
  /* Bash made BASH_REMATCH writable in 5.1. Let the shell recreate any
     missing, shadowed or attributed binding under its own version's rules. */
  SHELL_VAR *dest = var_lookup("BASH_REMATCH", shell_variables);
  if (!dest || dest != var_lookup("BASH_REMATCH", global_variables) || dest->context != 0 ||
      dest->attributes != (att_array | (DEFAULT_COMPAT_LEVEL < 51 ? att_readonly : 0)) ||
      dest->dynamic_value || dest->assign_func || !array_cell(dest)) return NULL;
  return dest;
}

static int word_match(WORD_LIST *args, int cached) {
  if (!args || !args->word || mark_modified_vars || echo_command_at_execute || function_trace_mode ||
      debugging_mode || unbound_vars_is_error || match_ignore_case || glob_ignore_case || shell_compatibility_level < 44 ||
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready"))
    return 1;
  const char *collate = setlocale(LC_COLLATE, NULL), *codeset = nl_langinfo(CODESET);
  if (!collate || (strcmp(collate, "C") && strcmp(collate, "POSIX") &&
                   strcmp(collate, "C.UTF-8") && strcmp(collate, "C.utf8")) ||
      (strcmp(codeset, "UTF-8") && strcmp(codeset, "ANSI_X3.4-1968"))) return 1;

  SHELL_VAR *dest = ordinary_rematch();
  if (!dest) return 1;
  char *word, *name = args->word->word;
  SHELL_VAR *pattern;
  int separated = cached && !strcmp(name, "separated");
  if (!args->next && (separated || !strcmp(name, "path"))) {
    SHELL_VAR *tail = var_lookup("tail", shell_variables);
    pattern = var_lookup(separated ? "rex_hascolon" : "rex", shell_variables);
    if (!local_scalar(tail) || !local_scalar(pattern)) return 1;
    word = tail->value;
  } else {
    if (!args->next || !args->next->word || args->next->next) return 1;
    if (!strcmp(name, "simple")) name = "_ble_syntax_bash_simple_rex_word";
    else if (!strcmp(name, "noglob")) name = "_ble_syntax_bash_simple_rex_noglob_word1";
    else if (cached && !strcmp(name, "expanded")) name = "_ble_syntax_bash_simple_rex_noglob_word2";
    else return 1;
    word = args->next->word->word;
    pattern = var_lookup(name, shell_variables);
    if (!pattern || !pattern->value || pattern->dynamic_value || pattern->assign_func ||
        (pattern->attributes & ~(att_local | att_exported | att_readonly))) return 1;
  }
  char sample[9];
  const char *subject = word;
  regex_t temporary, *regex;
  if (cached) {
    if (strlen(word) > 4096) return 1;
    regex = cached_word_regex(pattern->value, collate);
    if (!regex) return 1;
  } else {
    subject = ble_quoted_match_subject(word, pattern->value, sample);
    if (!subject || regcomp(&temporary, pattern->value, REG_EXTENDED)) return 1;
    regex = &temporary;
  }
  regmatch_t groups[11];
  size_t count = regex->re_nsub + 1;
  int rc = 0;
  if (separated) {
    /* Bash only exposes the last match in the && pair. A failed head
       clears BASH_REMATCH without evaluating the tail expression. */
    SHELL_VAR *head = var_lookup("head", shell_variables);
    SHELL_VAR *prefix = var_lookup("rex_nocolon", shell_variables);
    if (!local_scalar(head) || !local_scalar(prefix) || strlen(head->value) > 4096) return 1;
    uint32_t slot = ble_word_regex_slot(pattern->value);
    if ((slot != 6 && slot != 8) || ble_word_regex_slot(prefix->value) != slot - 1) return 1;
    regex_t *before = cached_word_regex(prefix->value, collate);
    if (!before) return 1;
    rc = regexec(before, head->value, 0, NULL, 0);
  }
  if (!rc) rc = count <= sizeof(groups)/sizeof(*groups)
    ? regexec(regex, subject, count, groups, 0) : REG_ESPACE;
  if (!cached) regfree(regex);
  if (cached && rc == REG_NOMATCH) {
    array_flush(array_cell(dest));
    INVALIDATE_EXPORTSTR(dest);
    return 3; /* definitive negative, distinct from unsupported */
  }
  if (rc || (!cached && (groups[0].rm_so || (size_t)groups[0].rm_eo != strlen(subject)))) return 1;

  /* Stage the complete result before replacing the live array. Unmatched
     groups are present with an empty value, just as in [[ WORD =~ ERE ]]. */
  char *copy = strdup(subject);
  if (!copy) return 1;
  ARRAY *result = array_create();
  if (!result) { free(copy); return 1; }
  int ok = cached || array_insert(result, 0, word) == 0;
  for (size_t k = cached ? 0 : 1; ok && k < count; ++k) {
    regoff_t start = groups[k].rm_so, end = groups[k].rm_eo;
    if (k == 1 && subject == sample) {
      ok = array_insert(result, k, word) == 0;
    } else if (start < 0) {
      ok = array_insert(result, k, "") == 0;
    } else {
      char saved = copy[end];
      copy[end] = 0;
      ok = array_insert(result, k, copy + start) == 0;
      copy[end] = saved;
    }
  }
  free(copy);
  if (!ok) { array_dispose(result); return 1; }
  ARRAY *old = array_cell(dest);
  var_setarray(dest, result);
  INVALIDATE_EXPORTSTR(dest);
  array_dispose(old);
  return 0;
}

/* Linked Bash arrays can seek only forward in 4.4. Position each cursor
   once and scan backwards; the alternate array implementation has direct lookup. */
#if DEFAULT_COMPAT_LEVEL < 52 && !defined(ALT_ARRAY_IMPLEMENTATION)
#define BLE_FORWARD_ONLY_ARRAY 1
#endif

struct parse_cursor {
  ARRAY *array;
#ifdef BLE_FORWARD_ONLY_ARRAY
  ARRAY_ELEMENT *cell;
#endif
};

static struct parse_cursor parse_cursor_at(ARRAY *array, long at) {
  struct parse_cursor cursor = { .array = array };
#ifdef BLE_FORWARD_ONLY_ARRAY
  ARRAY_ELEMENT *head = array_head(array);
  if (at >= array_num_elements(array)) cursor.cell = head;
  else if (at <= array_max_index(array) / 2) {
    cursor.cell = element_forw(head);
    while (element_index(cursor.cell) < at) cursor.cell = element_forw(cursor.cell);
  } else {
    cursor.cell = element_back(head);
    while (element_index(cursor.cell) > at) cursor.cell = element_back(cursor.cell);
  }
#endif
  return cursor;
}

static int parse_cell_empty(struct parse_cursor *cursor, long at) {
#ifndef BLE_FORWARD_ONLY_ARRAY
  const char *value = array_reference(cursor->array, at);
#else
  const char *value = cursor->cell == array_head(cursor->array) ? NULL : element_value(cursor->cell);
  cursor->cell = element_back(cursor->cell);
#endif
  return !value || !*value;
}

/* A replacement can keep the name, and a nonempty row may install a
   replacement between scans. Check the current definitions before eliding
   the two calls on empty cells. */
static int stock_shift_function(const char *fn_name, const char *def_name) {
  SHELL_VAR *fn = find_function(fn_name), *def = var_lookup(def_name, shell_variables);
  if (!fn || fn->attributes != att_function || !function_cell(fn) ||
      !def || def->attributes != 0 || def->dynamic_value || def->assign_func || !def->value ||
      def != var_lookup(def_name, global_variables)) return 0;
  return !strcmp(def->value, named_function_string(fn->name, function_cell(fn), FUNC_MULTILINE | FUNC_EXTERNAL));
}

static int skip_empty_states(int check) {
  if (!plain_setting("bleopt_syntax_debug", "") || var_lookup("FUNCNEST", shell_variables)) return 1;
  SHELL_VAR *j = var_lookup("shift2_j", shell_variables), *limit = var_lookup("limit", shell_variables);
  long start, stop;
  if (!local_scalar(j) || !local_scalar(limit) || limit->context != variable_context ||
      !decimal_offset(j->value, &start) || !decimal_offset(limit->value, &stop) ||
      start > INT_MAX || stop > start || start - stop < 4) return 1;
  ARRAY *stat = copyable_array(var_lookup("_ble_syntax_stat", shell_variables));
  ARRAY *nest = copyable_array(var_lookup("_ble_syntax_nest", shell_variables));
  if (!stat || !nest || array_num_elements(stat) != array_num_elements(nest) + 1 ||
      start > array_max_index(stat)) return 1;
  if (check) return !(stock_shift_function("ble/syntax/parse/shift.stat", "_ble_syntax_shift_stat_def") &&
                      stock_shift_function("ble/syntax/parse/shift.nest", "_ble_syntax_shift_nest_def"));
  struct parse_cursor states = parse_cursor_at(stat, start), parents = parse_cursor_at(nest, start);
  long k = start;
  while (k > stop && parse_cell_empty(&states, k) && parse_cell_empty(&parents, k)) --k;
  if (start - k < 4 ||
      !stock_shift_function("ble/syntax/parse/shift.stat", "_ble_syntax_shift_stat_def") ||
      !stock_shift_function("ble/syntax/parse/shift.nest", "_ble_syntax_shift_nest_def")) return 1;
  char value[32];
  snprintf(value, sizeof(value), "%ld", k);
  return bind_variable_value(j, value, 0) ? 0 : 1;
}

/* The empty cell at i has already been evaluated. Skip only consecutive
   empty cells: the caller still expands every nonempty tree node and invokes
   its range callback, which can change the array before the next scan. */
static int skip_empty_tree(void) {
  SHELL_VAR *name = var_lookup("tree_array", shell_variables);
  SHELL_VAR *off = var_lookup("tofs", shell_variables);
  SHELL_VAR *beg = var_lookup("beg", shell_variables), *i = var_lookup("i", shell_variables);
  if (!local_scalar(name) || name->context != variable_context ||
      (strcmp(name->value, "tail_syntax_tree") && strcmp(name->value, "_ble_syntax_tree")) ||
      !local_scalar(i) || i->context != variable_context || !local_scalar(beg) ||
      beg->context != variable_context || !local_scalar(off) || off->context != variable_context)
    return 1;
  ARRAY *tree = copyable_array(var_lookup(name->value, shell_variables));
  long start, limit, offset;
  if (!tree || !decimal_offset(i->value, &start) || !decimal_offset(beg->value, &limit) ||
      !decimal_offset(off->value + (off->value[0] == '-'), &offset) ||
      (off->value[0] != '-' && offset != 0) || start > INT_MAX ||
      offset >= limit || limit > start || start - limit < 32 || start - offset - 1 > array_max_index(tree))
    return 1;
  SHELL_VAR *node = var_lookup("node", shell_variables);
  if (!node || node->context != variable_context || node->attributes != (att_local | att_array) ||
      !copyable_array(node) || array_num_elements(array_cell(node)) != 0) return 1;
  long next = start - 1;
  struct parse_cursor cells = parse_cursor_at(tree, next - offset - 1);
  while (next >= limit && parse_cell_empty(&cells, next - offset - 1)) --next;
  if (next == start - 1) return 1;
  char value[32];
  snprintf(value, sizeof(value), "%ld", next + 1);
  return bind_variable_value(i, value, 0) ? 0 : 1;
}

static int skip_empty_parse_cells(WORD_LIST *args) {
  if (!args || !args->word || args->next || mark_modified_vars || echo_command_at_execute ||
      function_trace_mode || debugging_mode || unbound_vars_is_error ||
#if DEFAULT_COMPAT_LEVEL >= 50
      localvar_inherit ||
#endif
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready"))
    return 1;
  const char *mode = args->word->word;
  if (!strcmp(mode, "check")) return 0;
  if (!strcmp(mode, "check-states")) return skip_empty_states(1);
  if (!strcmp(mode, "states")) return skip_empty_states(0);
  if (!strcmp(mode, "tree")) return skip_empty_tree();
  return 1;
}

/* Copy checked spans of ordinary, dense Bash arrays directly into a new
   array. A shell slice expands each cell into a separate shell word. */
static int append_cells(ARRAY *out, ARRAY *in, long begin, long count) {
  if (!count) return 1;
  long at = array_num_elements(out);
#ifndef ALT_ARRAY_IMPLEMENTATION
  ARRAY_ELEMENT *cell = array_head(in);
  if (begin < array_num_elements(in) - begin) {
    cell = element_forw(cell);
    for (long j = 0; j < begin; ++j) cell = element_forw(cell);
  } else {
    for (long j = array_num_elements(in); j > begin; --j) cell = element_back(cell);
  }
#endif
  for (long j = 0; j < count; ++j) {
#ifdef ALT_ARRAY_IMPLEMENTATION
    char *value = array_reference(in, begin + j);
#else
    char *value = element_value(cell);
    cell = element_forw(cell);
#endif
    if (!value || array_insert(out, at + j, value) < 0) return 0;
  }
  return 1;
}

static void install_cells(SHELL_VAR *var, ARRAY *next) {
  ARRAY *old = array_cell(var);
  var_setarray(var, next);
  VUNSETATTR(var, att_invisible);
  INVALIDATE_EXPORTSTR(var);
  array_dispose(old);
}

static int empty_local_array(SHELL_VAR *v) {
  return v && v->context == variable_context &&
         (v->attributes & ~att_invisible) == (att_local | att_array) &&
         !v->dynamic_value && !v->assign_func && array_cell(v) &&
         array_num_elements(array_cell(v)) == 0;
}

/* Confirm the bound computed from the first and last insertion without
   joining two copies of the whole array. Other sources need not be sorted. */
static int confirm_prefix(WORD_LIST *args) {
  if (!args || !args->word || args->next) return 1;
  ARRAY *words = copyable_array(var_lookup("cand_word", shell_variables));
  if (!words || !array_num_elements(words)) return 1;
  const char *prefix = args->word->word;
  size_t len = strlen(prefix);
  for (long i = 0; i < array_num_elements(words); ++i) {
    const char *word = array_reference(words, i);
    if (!word || strncmp(word, prefix, len)) return 1;
  }
  return 0;
}

extern bool ble_pack_file(const char *, const char *, const char *, unsigned char *, size_t);

/* No shell evaluation between reading the live inputs and installing all
   three tables. Bound synchronous work so large jobs retain async polling. */
static int pack_files(WORD_LIST *args) {
  if (args || mark_modified_vars || echo_command_at_execute || function_trace_mode ||
      debugging_mode || locale_mb_cur_max <= 1 || strcmp(nl_langinfo(CODESET), "UTF-8") ||
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready") ||
      !plain_setting("ACTION", "file") || !plain_setting("DATA", "")) return 1;
  SHELL_VAR *prefix = var_lookup("COMP_PREFIX", shell_variables);
  SHELL_VAR *size = var_lookup("n", shell_variables);
  long n;
  if (!local_scalar(prefix) || !local_scalar(size) || !decimal_offset(size->value, &n) ||
      n < 500 || n > 32768 || strlen(prefix->value) > 256) return 1;
  ARRAY *names = copyable_array(var_lookup("cands", shell_variables));
  ARRAY *words = copyable_array(var_lookup("inserts", shell_variables));
  if (!names || !words || array_num_elements(names) != n || array_num_elements(words) != n) return 1;
  SHELL_VAR *dst[] = {var_lookup("cand_cand", shell_variables), var_lookup("cand_word", shell_variables),
                      var_lookup("cand_pack", shell_variables)};
  for (int j = 0; j < 3; ++j)
    if (!copyable_array(dst[j]) || !local_p(dst[j]) || array_num_elements(array_cell(dst[j]))) return 1;

  ARRAY *packs = array_create();
  unsigned char row[8192] = {0};
  size_t bytes = 0;
  if (!packs) return 1;
#ifndef ALT_ARRAY_IMPLEMENTATION
  /* Bash 4.4 shares the last lookup across arrays. Alternating indexed
     lookups would repeatedly walk both lists from the beginning. */
  ARRAY_ELEMENT *a_cell = array_head(names), *b_cell = array_head(words);
#endif
  for (long i = 0; i < n; ++i) {
#ifdef ALT_ARRAY_IMPLEMENTATION
    const char *name = array_reference(names, i), *word = array_reference(words, i);
#else
    a_cell = element_forw(a_cell);
    b_cell = element_forw(b_cell);
    const char *name = element_value(a_cell), *word = element_value(b_cell);
#endif
    if (!name || !word || strnlen(name, sizeof(row)) == sizeof(row) ||
        strnlen(word, sizeof(row)) == sizeof(row) ||
        !ble_pack_file(name, word, prefix->value, row, sizeof(row)) ||
        (bytes += strlen((char *)row)) > 4 * 1024 * 1024 ||
        array_insert(packs, i, (char *)row) < 0) {
      array_dispose(packs);
      return 1;
    }
  }
  ARRAY *a = array_copy(names), *b = array_copy(words);
  if (!a || !b) {
    if (a) array_dispose(a);
    if (b) array_dispose(b);
    array_dispose(packs);
    return 1;
  }
  install_cells(dst[0], a);
  install_cells(dst[1], b);
  install_cells(dst[2], packs);
  return 0;
}

static int save_parse_tail(WORD_LIST *args) {
  static const char *const source[] = {"_ble_syntax_stat", "_ble_syntax_tree", "_ble_syntax_nest", "_ble_syntax_attr"};
  static const char *const target[] = {"tail_syntax_stat", "tail_syntax_tree", "tail_syntax_nest", "tail_syntax_attr"};
  SHELL_VAR *j = var_lookup("j2", shell_variables), *i = var_lookup("i2", shell_variables);
  SHELL_VAR *n = var_lookup("iN", shell_variables);
  long begin, end, length;
  if (args || !plain_setting("bleopt_native_backend", "auto") ||
      !plain_setting("_ble_syntax_scope_status", "ready") ||
      !local_scalar(j) || !local_scalar(i) || !local_scalar(n) ||
      !decimal_offset(j->value, &begin) || !decimal_offset(i->value, &end) ||
      !decimal_offset(n->value, &length) || end > length || length >= INT_MAX ||
      (!(begin >= 4096 && length-end <= 64) && length-end < 1024)) return 1;
  SHELL_VAR *to[4];
  ARRAY *next[4] = {NULL};
  int ok = 1;
  for (int k = 0; k < 4; ++k) {
    ARRAY *from = copyable_array(var_lookup(source[k], shell_variables));
    to[k] = var_lookup(target[k], shell_variables);
    long count = length - end + (k == 0);
    if (!from || array_num_elements(from) - begin != count || !empty_local_array(to[k]) ||
        !(next[k] = array_create()) || !append_cells(next[k], from, begin, count)) {
      ok = 0;
      break;
    }
  }
  for (int k = 0; k < 4; ++k) {
    if (ok) install_cells(to[k], next[k]);
    else if (next[k]) array_dispose(next[k]);
  }
  return !ok;
}

static int changed_readers_match(const char *, const char *const *);
extern bool ble_layout_frame(const char *, size_t, const char *const *, size_t, void *,
                             bool (*)(void *, size_t, const char *));

static bool append_layout_cell(void *tables, size_t k, const char *cell) {
  ARRAY *table = ((ARRAY **)tables)[k];
  return array_insert(table, array_num_elements(table), (char *)cell) == 0;
}

/* A full replacement retains just the initial prompt position. Commit only
   after Rust has produced all four sections and their footer. */
static int layout_frame(WORD_LIST *args) {
  static const char *const readers[] = {
    "ble/util/assign", "ble/util/assign-array", "ble/util/assign/consume", "ble/util/assign/mktmp",
    "ble/util/assign/rmtmp", "ble/textmap#update/.read-native", "ble/textmap#update/.read-native-records", NULL
  };
  if (mark_modified_vars || echo_command_at_execute || function_trace_mode || debugging_mode ||
      unbound_vars_is_error || match_ignore_case || find_function("mapfile") ||
      !changed_readers_match("_ble_textmap_width_functions", readers) ||
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready"))
    return 1;
  SHELL_VAR *span = var_lookup("span", shell_variables), *size = var_lookup("size", shell_variables);
  long n;
  if (!local_scalar(span) || span->context != variable_context || !local_scalar(size) ||
      size->context != variable_context || !decimal_offset(size->value, &n) ||
      n < 256 || n > 262144 || strlen(span->value) > (size_t)n * 4) return 1;
  const char *argv[2062];
  size_t argc = 0;
  for (; args; args = args->next) {
    if (!args->word || argc == sizeof(argv)/sizeof(*argv)) return 1;
    argv[argc++] = args->word->word;
  }
  static const char *const names[] = {
    "_ble_textmap_pos", "_ble_textmap_glyph", "ble_textarea_native_plain", "_ble_textmap_ichg"
  };
  SHELL_VAR *dst[4];
  for (int k = 0; k < 4; ++k) {
    dst[k] = var_lookup(names[k], shell_variables);
    ARRAY *a = copyable_array(dst[k]);
    if (!a || (k == 2 ? (!local_p(dst[k]) || array_num_elements(a)) : local_p(dst[k]))) return 1;
  }
  char *start = array_reference(array_cell(dst[0]), 0);
  if (!start) return 1;
  ARRAY *next[4] = {array_create(), array_create(), array_create(), array_create()};
  int ok = next[0] && next[1] && next[2] && next[3] &&
           append_layout_cell(next, 0, start) &&
           ble_layout_frame(span->value, n, argv, argc, next, append_layout_cell);
  for (int k = 0; k < 4; ++k) {
    if (ok) install_cells(dst[k], next[k]);
    else if (next[k]) array_dispose(next[k]);
  }
  return !ok;
}

static int prepare_layout_tail(WORD_LIST *args) {
  if (args || !plain_setting("bleopt_native_backend", "auto") ||
      !plain_setting("_ble_syntax_scope_status", "ready") || find_function("local") || find_function("shopt") ||
      var_lookup("_ble_local_splice", shell_variables)) return 1;
  const char *const bounds[] = {"dbeg", "dend0", "dend", "iN"};
  long n[4];
  for (int k = 0; k < 4; ++k) {
    SHELL_VAR *v = var_lookup(bounds[k], shell_variables);
    if (!local_scalar(v) || v->context != variable_context || !decimal_offset(v->value, &n[k])) return 1;
  }
  long begin = n[0], old_end = n[1], end = n[2], length = n[3];
  if (begin > old_end || begin > end || end > length || length >= INT_MAX ||
      old_end >= INT_MAX - (length-end) || length-end < 1024) return 1;
  long count = length-end, blanks = end-begin;
  SHELL_VAR *saved = var_lookup("old_pos", shell_variables);
  SHELL_VAR *dest[] = {var_lookup("_ble_textmap_pos", shell_variables), var_lookup("_ble_textmap_glyph", shell_variables)};
  SHELL_VAR *prototype = var_lookup("_ble_array_prototype", shell_variables);
  ARRAY *src[2], *pad = copyable_array(prototype);
  if (!empty_local_array(saved) || !pad || prototype->attributes != att_array || array_num_elements(pad) < blanks)
    return 1;
  for (int k = 0; k < 2; ++k) {
    if (!(src[k] = copyable_array(dest[k])) || dest[k]->attributes != att_array ||
        array_num_elements(src[k]) != old_end+count+(k==0)) return 1;
  }
  ARRAY *old_pos = array_create(), *next[2] = {NULL};
  int ok = old_pos && append_cells(old_pos, src[0], old_end, count+1);
  for (int k = 0; ok && k < 2; ++k) {
    long offset = k==0;
    next[k] = array_create();
    ok = next[k] && append_cells(next[k], src[k], 0, begin+offset) &&
         append_cells(next[k], pad, 0, blanks) && append_cells(next[k], src[k], old_end+offset, count);
  }
  if (ok) install_cells(saved, old_pos);
  else if (old_pos) array_dispose(old_pos);
  for (int k = 0; k < 2; ++k) {
    if (ok) install_cells(dest[k], next[k]);
    else if (next[k]) array_dispose(next[k]);
  }
  return !ok;
}

static int copy_cells(WORD_LIST *args) {
  if (!args || !args->word || !args->next || !args->next->word) return 1;
  SHELL_VAR *dst = var_lookup(args->next->word->word, shell_variables);
  ARRAY *from = copyable_array(var_lookup(args->word->word, shell_variables));
  ARRAY *old = copyable_array(dst);
  if (!from || !old || from == old) return 1;
  long n = array_num_elements(from), dest_n = array_num_elements(old), begin = 0, end = n, length = n;
  if (n < 1024) return 1;
  args = args->next->next;
  if (args) {
    long expected;
    if (!args->word || !decimal_offset(args->word->word, &expected) || n != expected) return 1;
    args = args->next;
  }
  if (args && !args->next) {
    /* A full plain-layer replacement must consume the old suffix too. */
    long max_old_size;
    if (!args->word || !decimal_offset(args->word->word, &max_old_size) || dest_n > max_old_size) return 1;
  } else if (args) {
    WORD_LIST *size_arg = args->next->next;
    long count;
    if (!args->word || !args->next->word || !size_arg || !size_arg->word || size_arg->next ||
        !decimal_offset(args->word->word, &begin) || !decimal_offset(args->next->word->word, &end) ||
        !decimal_offset(size_arg->word->word, &count) ||
        begin > end || end > n || begin > dest_n || end - begin != count) return 1;
    length = dest_n > end ? dest_n : end;
    if (length < n || begin > 64 || length-end > 64-begin) return 1;
  }
  ARRAY *next = array_copy(from);
  if (!next) return 1;
  /* Retain the destination cells on either side of the replaced range. */
  long kept = length - (end - begin);
  for (long k = 0; k < kept; ++k) {
    long i = k < begin ? k : end + (k - begin);
    char *value = array_reference(old, i);
    if (!value || array_insert(next, i, value) < 0) { array_dispose(next); return 1; }
  }
  var_setarray(dst, next);
  INVALIDATE_EXPORTSTR(dst);
  array_dispose(old);
  return 0;
}

/* A small change near the end of a dense editor array need not expand its
   whole prefix into shell words. Work only on ordinary, directly bound
   arrays. An older adapter or a sparse array keeps the shell assignment. */
static int splice_cells(WORD_LIST *args) {
  long bounds[3], expected = -1;
  int suffix = 0;
  for (int i = 0; i < 3; ++i) {
    if (!args || !args->word) return 1;
    if (i == 1 && !strcmp(args->word->word, "suffix")) {
      suffix = 1;
      bounds[i] = 0;
    } else if (!decimal_offset(args->word->word, &bounds[i])) return 1;
    args = args->next;
  }
  if (!args || !args->word || (!suffix && bounds[0] > bounds[1]) || bounds[0] > bounds[2]) return 1;
  SHELL_VAR *target = var_lookup(args->word->word, shell_variables);
  args = args->next;
  if (args && (args->next || !args->word || !decimal_offset(args->word->word, &expected))) return 1;
  SHELL_VAR *prototype = var_lookup("_ble_array_prototype", shell_variables);
  if (!target || !prototype || target == prototype ||
      target->attributes != att_array || prototype->attributes != att_array ||
      !target->value || !prototype->value || target->dynamic_value || target->assign_func ||
      prototype->dynamic_value || prototype->assign_func) return 1;
  ARRAY *dst = array_cell(target), *src = array_cell(prototype);
  long begin = bounds[0], old_end = bounds[1], new_end = bounds[2];
  long count = array_num_elements(dst), blanks = new_end - begin;
  if (array_max_index(dst) != count - 1 || array_max_index(src) != array_num_elements(src) - 1 ||
      (expected >= 0 && count != expected) || begin > count ||
      (suffix ? new_end : blanks) > array_num_elements(src) || new_end > INT_MAX) return 1;
  if (suffix || old_end > count) old_end = count;
  long tail = count - old_end;
  if (tail > 64 || new_end > INT_MAX - tail) return 1;
  /* Shift away from the source cells before writing the new placeholders. */
  if (new_end > old_end) {
    for (long i = tail; i-- > 0;)
      array_insert(dst, new_end + i, array_reference(dst, old_end + i));
  } else if (new_end < old_end) {
    for (long i = 0; i < tail; ++i)
      array_insert(dst, new_end + i, array_reference(dst, old_end + i));
    for (long i = count; i-- > new_end + tail;)
      array_dispose_element(array_remove(dst, i));
  }
  for (long i = 0; i < blanks; ++i) array_insert(dst, begin + i, array_reference(src, (suffix ? begin : 0) + i));
  return 0;
}

/* The first three arrays hold the color layers. The composed glyph buffer
   has one extra cell for the final style. */
static const char *const paint_arrays[] = {
  "_ble_highlight_layer_syntax1_table", "_ble_highlight_layer_syntax2_table",
  "_ble_highlight_layer_syntax3_table", "_ble_highlight_layer_plain_buff",
  "_ble_highlight_layer_syntax_buff"
};

/* An indexed slice at the end of a large Bash array walks its entire
   prefix. Check its last index and count without evaluating any subscript. */
static int dense_color_buffers(WORD_LIST *args) {
  SHELL_VAR *size = var_lookup("iN", shell_variables);
  long n;
  if (args || !local_scalar(size) || !decimal_offset(size->value, &n) ||
      n < 16384 || n >= INT_MAX || find_function("local")) return 1;
  for (int k = 0; k < 5; ++k) {
    ARRAY *a = copyable_array(var_lookup(paint_arrays[k], shell_variables));
    if (!a || array_num_elements(a) != n + (k == 4)) return 1;
  }
  return 0;
}

extern bool ble_paint_cached_range(void *, int64_t, int64_t, const char *,
                                    const char *(*)(void *, size_t, int64_t),
                                    bool (*)(void *, int64_t, const char *));
static const char *read_paint_cell(void *ctx, size_t table, int64_t i) {
  return (arrayind_t)i == i ? array_reference(((ARRAY **)ctx)[table], i) : NULL;
}
static bool write_paint_cell(void *ctx, int64_t i, const char *value) {
  return array_insert(((ARRAY **)ctx)[5], i, (char *)value) >= 0;
}

extern bool ble_paint_group(void *, int64_t, const char *, const char *, bool,
                            const char *(*)(void *, size_t, int64_t),
                            bool (*)(void *, int64_t, const char *));

static int paint_group(WORD_LIST *args) {
  SHELL_VAR *tree = var_lookup("_ble_syntax_tree", shell_variables);
  ARRAY *cells = copyable_array(tree);
  WORD_LIST *mode = args && args->next ? args->next->next : NULL;
  if (mode && (mode->next || !mode->word || strcmp(mode->word->word, "quoted"))) return 1;
  if (!args || !args->word || !args->next || !args->next->word ||
      !cells || local_p(tree) || echo_command_at_execute || function_trace_mode || debugging_mode ||
      mark_modified_vars || unbound_vars_is_error || match_ignore_case ||
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready") ||
      !plain_setting("stock_declarations", "1")) return 1;
  ARRAY *tables[6] = {cells, NULL, NULL, NULL, NULL, cells};
  return !ble_paint_group(tables, array_num_elements(cells), args->word->word, args->next->word->word,
                          mode != NULL, read_paint_cell, write_paint_cell);
}

extern bool ble_word_colors(void *, int64_t, int64_t, int64_t, int64_t, int64_t,
                            const char *(*)(void *, size_t, int64_t),
                            bool (*)(void *, int64_t, const char *));

static int word_colors(WORD_LIST *args) {
  SHELL_VAR *size = var_lookup("iN", shell_variables);
  SHELL_VAR *dst = var_lookup(paint_arrays[1], shell_variables);
  ARRAY *old = copyable_array(dst);
  ARRAY *tables[6] = {copyable_array(var_lookup("_ble_syntax_tree", shell_variables))};
  long n, bounds[4];
  for (int j = 0; j < 4; ++j, args = args->next)
    if (!args || !decimal_offset(args->word->word, &bounds[j])) return 1;
  long first = bounds[0], last = bounds[1], begin = bounds[2], end = bounds[3];
  if (args || echo_command_at_execute || function_trace_mode || debugging_mode ||
      mark_modified_vars || unbound_vars_is_error || match_ignore_case ||
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready") ||
      !local_scalar(size) || !decimal_offset(size->value, &n) || n < 1 || n > 4194304 ||
      first > last || last > n || begin > end || end > n ||
      !tables[0] || array_num_elements(tables[0]) != n || !old || local_p(dst) ||
      array_num_elements(old) != n || find_function("local")) return 1;

  /* Keep the original layer intact until the entire tree has been checked. */
  tables[5] = array_create();
  if (!tables[5]) return 1;
  for (long i = 0; i < begin; ++i)
    if (array_insert(tables[5], i, array_reference(old, i)) < 0) goto fail;
  if (!ble_word_colors(tables, n, first, last, begin, end, read_paint_cell, write_paint_cell)) goto fail;
  for (long i = end; i < n; ++i)
    if (array_insert(tables[5], i, array_reference(old, i)) < 0) goto fail;
  if (array_num_elements(tables[5]) != n) goto fail;
  install_cells(dst, tables[5]);
  return 0;
fail:
  array_dispose(tables[5]);
  return 1;
}

extern int32_t ble_read_paste(bool, void *, void (*)(void *, const char *));

static void save_paste_packet(void *dst, const char *packet) {
  bind_variable_value((SHELL_VAR *)dst, (char *)packet, 0);
}

/* Reject indirect destinations and tracing before consuming any bytes.
   Status 2 means the backup has been saved for the ordinary decoder. */
static int read_paste(WORD_LIST *args) {
  SHELL_VAR *dst = var_lookup("packet", shell_variables);
  if ((args && (!args->word || args->next || strcmp(args->word->word, "codes"))) ||
      !local_scalar(dst) || dst->context != variable_context || *dst->value ||
      echo_command_at_execute || function_trace_mode || debugging_mode ||
      mark_modified_vars || unbound_vars_is_error || match_ignore_case ||
      !plain_setting("bleopt_native_backend", "auto") ||
      !plain_setting("_ble_syntax_scope_status", "ready")) return 1;
  return ble_read_paste(args != NULL, dst, save_paste_packet);
}

struct simple_output {
  SHELL_VAR *header;
  ARRAY *table[3];
  long count;
};
extern int32_t ble_simple_batch(const char *, size_t, const char **, void *,
                               bool (*)(void *, const char *, const unsigned char **, const size_t *));

static bool save_simple(void *ctx, const char *header, const unsigned char **data, const size_t *sizes) {
  struct simple_output *out = ctx;
  /* A fresh parse reserves dense empty rows. Check all three destinations
     before writing only the nonempty records from the CLI's table builder. */
  for (int k = 0; k < 3; ++k) {
    struct parse_cursor cells = parse_cursor_at(out->table[k], out->count - 1);
    for (long i = out->count; i--;)
      if (!parse_cell_empty(&cells, i)) return false;
    long n = 0;
    for (size_t j = 0; j < sizes[k]; ++j) n += !data[k][j];
    if (n > out->count || (sizes[k] && data[k][sizes[k]-1])) return false;
  }
  if (!bind_variable_value(out->header, (char *)header, 0)) return false;
  for (int k = 0; k < 3; ++k) {
    long i = 0;
    for (size_t j = 0; j < sizes[k]; ++i) {
      char *value = (char *)data[k] + j;
      if (*value) array_insert(out->table[k], i, value);
      j += strlen(value) + 1;
    }
  }
  return true;
}

static int simple_batch(WORD_LIST *args) {
  SHELL_VAR *src = var_lookup("text", shell_variables);
  struct simple_output out = { .header = var_lookup("_ble_local_simple_header", shell_variables) };
  if (!local_scalar(src) || !local_scalar(out.header) || out.header->context != variable_context ||
      *out.header->value || echo_command_at_execute || function_trace_mode || debugging_mode ||
      unbound_vars_is_error || mark_modified_vars || match_ignore_case ||
      strcmp(nl_langinfo(CODESET), "UTF-8") || !ordinary_rematch() ||
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready") ||
      !args || !args->word || !decimal_offset(args->word->word, &out.count) ||
      out.count < 256 || out.count > 262144) return 1;
  static const char *const names[] = {"_ble_syntax_stat", "_ble_syntax_tree", "_ble_syntax_attr"};
  for (int k = 0; k < 3; ++k) {
    SHELL_VAR *v = var_lookup(names[k], shell_variables);
    out.table[k] = copyable_array(v);
    if (!out.table[k] || local_p(v) || array_num_elements(out.table[k]) != out.count) return 1;
  }
  const char *words[256];
  size_t n = 0;
  for (args = args->next; args; args = args->next) {
    if (!args->word || n == 256) return 1;
    words[n++] = args->word->word;
  }
  return ble_simple_batch(src->value, n, words, &out, save_simple);
}

extern bool ble_unpack_paste(unsigned char *, size_t, void *,
                             bool (*)(void *, const char *, const char *, const char *));

static bool save_paste_fields(void *ctx, const char *match, const char *raw, const char *text) {
  ARRAY **fields = ctx;
  return array_insert(fields[0], 0, (char *)text) == 0 &&
         array_insert(fields[1], 0, (char *)match) == 0 &&
         array_insert(fields[1], 1, (char *)raw) == 0;
}

/* Stage the text and both captures of the Bash header match. On failure the
   original packet is still intact, so the decoder never rereads the tty. */
static int unpack_paste(WORD_LIST *args) {
  SHELL_VAR *packet = var_lookup("packet", shell_variables);
  SHELL_VAR *dst = var_lookup("ble_terminal_paste", shell_variables);
  SHELL_VAR *raw = var_lookup("ble_paste_raw", shell_variables);
  SHELL_VAR *rematch = ordinary_rematch();
  if (args || !local_scalar(packet) || packet->context != variable_context ||
      !local_scalar(raw) || *raw->value || raw->context >= variable_context ||
      !dst || dst->context != raw->context || dst->attributes != (att_local | att_array) ||
      dst->dynamic_value || dst->assign_func || !array_cell(dst) || array_num_elements(array_cell(dst)) ||
      !rematch || echo_command_at_execute || function_trace_mode || debugging_mode ||
      mark_modified_vars || unbound_vars_is_error || match_ignore_case ||
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready") ||
      !plain_setting("bleopt_decode_abort_char", "28") || !plain_setting("paste_codes", "") ||
      !plain_setting("_ble_util_locale_encoding", "UTF-8")) return 1;
  unsigned char *copy = (unsigned char *)strdup(packet->value);
  if (!copy) return 1;
  ARRAY *fields[] = {array_create(), array_create()};
  bool ok = fields[0] && fields[1] &&
    ble_unpack_paste(copy, strlen(packet->value), fields, save_paste_fields);
  free(copy);
  if (!ok) {
    if (fields[0]) array_dispose(fields[0]);
    if (fields[1]) array_dispose(fields[1]);
    return 1;
  }
  install_cells(dst, fields[0]);
  install_cells(rematch, fields[1]);
  return 0;
}

extern bool ble_tree_links(void *, int64_t, const char *(*)(void *, size_t, int64_t),
                           bool (*)(void *, int64_t, const char *));

static int plan_tree(ARRAY **tables, long *length) {
  SHELL_VAR *size = var_lookup("iN", shell_variables);
  tables[0] = copyable_array(var_lookup("_ble_syntax_tree", shell_variables));
  long n;
  if (echo_command_at_execute || function_trace_mode || debugging_mode ||
      mark_modified_vars || unbound_vars_is_error || match_ignore_case ||
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready") ||
      !local_scalar(size) || !decimal_offset(size->value, &n) || n < 1 || n > 4194304 ||
      !tables[0] || array_num_elements(tables[0]) != n) return 1;
  *length = n;
  return 0;
}

extern bool ble_literal_groups(void *, int64_t, const char *, const char **,
                               const char *(*)(void *, size_t, int64_t),
                               bool (*)(void *, int64_t, const char *));

static int literal_groups(WORD_LIST *args) {
  const char *argv[12];
  for (size_t i = 0; i < 12; i++, args = args->next) {
    if (!args || !args->word) return 1;
    argv[i] = args->word->word;
  }
  ARRAY *tables[6] = {0};
  long n;
  SHELL_VAR *dst = var_lookup("groups", shell_variables);
  SHELL_VAR *text = var_lookup("text", shell_variables);
  tables[1] = copyable_array(var_lookup("_ble_syntax_attr", shell_variables));
  if (args || plan_tree(tables, &n) || !local_scalar(text) || !empty_local_array(dst) ||
      !tables[1] || array_num_elements(tables[1]) != n) return 1;
  tables[5] = array_create();
  if (!tables[5]) return 1;
  if (!ble_literal_groups(tables, n, text->value, argv, read_paint_cell, write_paint_cell)) {
    array_dispose(tables[5]);
    return 1;
  }
  install_cells(dst, tables[5]);
  return 0;
}

extern bool ble_word_plan(void *, int64_t, const char *, size_t, const char **,
                          const char *(*)(void *, size_t, int64_t),
                          bool (*)(void *, int64_t, const char *));

static bool write_plan_cell(void *ctx, int64_t i, const char *value) {
  ARRAY **tables = ctx;
  /* Command references include slot zero for pending visits. The remaining
     records belong to the data array. Indexed plans use just one array. */
  int64_t n = array_num_elements(tables[0]);
  if (tables[4] && i > n) return array_insert(tables[4], i - n - 1, (char *)value) >= 0;
  return write_paint_cell(ctx, i, value);
}

static int word_plan(WORD_LIST *args) {
  const char *kinds[5];
  size_t count = 0;
  for (; args; args = args->next) {
    if (!args->word || count == 5) return 1;
    kinds[count++] = args->word->word;
  }
  ARRAY *tables[6] = {0};
  long n;
  if ((count != 1 && count != 5) || plan_tree(tables, &n)) return 1;
  int commands = count == 5;
  SHELL_VAR *text = var_lookup(commands ? "_ble_syntax_text" : "text", shell_variables);
  SHELL_VAR *dst = var_lookup(commands ? "__ble_command_refs" : "ble_highlight_indexed_words", shell_variables);
  SHELL_VAR *data = commands ? var_lookup("__ble_command_data", shell_variables) : NULL;
  if (!text || (text->attributes & ~att_local) || !text->value || text->dynamic_value || text->assign_func ||
      !empty_local_array(dst) || (commands && !empty_local_array(data))) return 1;
  tables[5] = array_create();
  if (commands) tables[4] = array_create();
  if (!tables[5] || (commands && !tables[4]) ||
      !ble_word_plan(tables, n, text->value, count, kinds, read_paint_cell, write_plan_cell) ||
      (commands && (array_num_elements(tables[5]) != n + 1 || !array_num_elements(tables[4])))) {
    if (tables[5]) array_dispose(tables[5]);
    if (tables[4]) array_dispose(tables[4]);
    return 1;
  }
  install_cells(dst, tables[5]);
  if (commands) install_cells(data, tables[4]);
  return 0;
}

static int tree_links(WORD_LIST *args) {
  SHELL_VAR *dst = var_lookup("_ble_local_index", shell_variables);
  ARRAY *tables[6] = {0};
  long n;
  if (args || !empty_local_array(dst) || plan_tree(tables, &n)) return 1;
  tables[5] = array_create();
  if (!tables[5]) return 1;
  if (!ble_tree_links(tables, n, read_paint_cell, write_paint_cell) || array_num_elements(tables[5]) != 2) {
    array_dispose(tables[5]);
    return 1;
  }
  install_cells(dst, tables[5]);
  return 0;
}

#ifndef BLE_FORWARD_ONLY_ARRAY
extern bool ble_color_transitions(void *, int64_t, const char *(*)(void *, size_t, int64_t),
                                  bool (*)(void *, int64_t, const char *));
extern bool ble_paint_styles(void *, int64_t, const char *, const char *(*)(void *, size_t, int64_t),
                             bool (*)(void *, int64_t, const char *));

/* Keep terminal style resolution in Bash, between the two Rust calls.
   A callback can change the plain layer, so recheck its shape on entry. */
static int full_frame(WORD_LIST *args, int paint) {
  SHELL_VAR *size = var_lookup("len", shell_variables);
  long n;
  if (args || echo_command_at_execute || function_trace_mode || debugging_mode ||
      mark_modified_vars || unbound_vars_is_error || match_ignore_case ||
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready") ||
      !local_scalar(size) || !decimal_offset(size->value, &n) || n < 256 || n > 4194304) return 1;
  SHELL_VAR *rows = var_lookup("changes", shell_variables);
  SHELL_VAR *dst = var_lookup(paint_arrays[4], shell_variables);
  ARRAY *tables[6] = {0};
  if (!paint) {
    if (!empty_local_array(rows)) return 1;
    for (int j = 0; j < 3; ++j) {
      tables[j] = copyable_array(var_lookup(paint_arrays[j], shell_variables));
      if (!tables[j] || array_num_elements(tables[j]) != n) return 1;
    }
    tables[5] = array_create();
    if (!tables[5]) return 1;
    if (!ble_color_transitions(tables, n, read_paint_cell, write_paint_cell)) goto fail;
    install_cells(rows, tables[5]);
  } else {
    ARRAY *changes = copyable_array(rows);
    SHELL_VAR *styles = var_lookup("styles", shell_variables);
    tables[3] = copyable_array(styles);
    tables[4] = copyable_array(var_lookup(paint_arrays[3], shell_variables));
    if (!changes || !local_p(rows) || array_num_elements(changes) != 2 ||
        !tables[3] || !local_p(styles) || !tables[4] || array_num_elements(tables[4]) != n ||
        !copyable_array(dst) || local_p(dst)) return 1;
    const char *positions = array_reference(changes, 1);
    if (!positions) return 1;
    tables[5] = array_copy(tables[4]);
    if (!tables[5]) return 1;
    if (!ble_paint_styles(tables, n, positions, read_paint_cell, write_paint_cell)) goto fail;
    install_cells(dst, tables[5]);
  }
  return 0;
fail:
  array_dispose(tables[5]);
  return 1;
}

#endif
extern bool ble_paint_changed_glyphs(void *, int64_t, int64_t,
                                    const char *(*)(void *, size_t, int64_t),
                                    bool (*)(void *, int64_t, const char *));

/* Compare the same external function bodies as declare -pf. Reject traced
   or otherwise nonordinary functions before any geometry cell is changed. */
static int changed_readers_match(const char *snapshot, const char *const *names) {
  SHELL_VAR *expected = var_lookup(snapshot, shell_variables);
  if (!expected || expected != var_lookup(snapshot, global_variables) || expected->attributes ||
      !expected->value || expected->dynamic_value || expected->assign_func) return 0;
  const char *rest = expected->value;
  for (; *names; ++names) {
    SHELL_VAR *fn = find_function(*names);
    if (!fn || fn->attributes != att_function || !function_cell(fn)) return 0;
    const char *body = named_function_string(fn->name, function_cell(fn), FUNC_MULTILINE | FUNC_EXTERNAL);
    if (!body) return 0;
    size_t n = strlen(body);
    if (strncmp(rest, body, n)) return 0;
    rest += n;
    if (names[1] && *rest++ != '\n') return 0;
  }
  return !*rest;
}

extern bool ble_label(const char *, size_t, void *,
                      bool (*)(void *, size_t, const char *, uint32_t));

struct label_buffers {
  ARRAY *cells, *styles;
  const char *reset;
};

static bool label_cell(void *ctx, size_t i, const char *s, uint32_t style) {
  struct label_buffers *out = ctx;
  if (style) {
    char number[16];
    snprintf(number, sizeof(number), "%u", (unsigned)style);
    if (array_insert(out->styles, i, number)) return false;
  }
  return array_insert(out->cells, i, (char *)(s ? s : out->reset)) == 0;
}

static int trace_label(WORD_LIST *args) {
  static const char *const readers[] = {
    "ble/canvas/trace/.SGR", "ble/canvas/trace/.put-sgr.draw", "ble/canvas/put.draw",
    "ble/color/read-sgrspec", "ble/color/read-sgrspec/.arg-next", "ble/string#split",
    "ble/color/g.setfg-index", "ble/color/g#setfg-index", "ble/color/g.compose",
    "ble/color/g#compose", "ble/color/g#append", "ble/color/g2sgr",
    "ble/color/g2sgr-ansi", "ble/color/g2sgr/.impl", "ble/color/g2sgr-ansi/.impl", NULL
  };
  SHELL_VAR *cells = var_lookup("__ble_label", shell_variables);
  SHELL_VAR *styles = var_lookup("__ble_label_styles", shell_variables);
  SHELL_VAR *text = var_lookup("text", shell_variables);
  SHELL_VAR *reset = var_lookup("opt_sgr0", shell_variables);
  long cols;
  if (args || !empty_local_array(cells) || !empty_local_array(styles) ||
      !local_scalar(text) || !local_scalar(reset) ||
      echo_command_at_execute || function_trace_mode || debugging_mode || mark_modified_vars ||
      unbound_vars_is_error || match_ignore_case || !plain_setting("bleopt_native_backend", "auto") ||
      !plain_setting("_ble_syntax_scope_status", "ready") ||
      !plain_setting("_ble_color_gflags_Bold", "0x01") ||
      !plain_setting("_ble_color_gflags_FgIndexedColor", "0x0000000000010000") ||
      !plain_setting("_ble_color_gflags_FgMask", "0x01000000FFFFFF00")) return 1;
  SHELL_VAR *width = var_lookup("cols", shell_variables);
  if (!local_scalar(width) || !decimal_offset(width->value, &cols) || cols <= 0) return 1;
  /* Outside ANSI mode, read-sgrspec interprets terminfo aliases. */
  if (!plain_setting("trace_g2sgr", "ble/color/g2sgr-ansi")) {
    SHELL_VAR *map = var_lookup("_ble_term_sgr_term2ansi", shell_variables);
    if (!map || map->attributes != att_array || map->dynamic_value || map->assign_func ||
        !array_cell(map)) return 1;
    static const int codes[] = {1, 30, 31, 32, 33, 34, 35, 36, 37, 38};
    for (size_t i = 0; i < sizeof(codes) / sizeof(*codes); i++) {
      int k = codes[i];
      const char *value = array_reference(array_cell(map), k);
      long n;
      if (value && *value && (!decimal_offset(value, &n) || n != k)) return 1;
    }
  }
  if (!changed_readers_match("_ble_canvas_label_defs", readers)) return 1;
  struct label_buffers out = {array_cell(cells), array_cell(styles), reset->value};
  return !ble_label(text->value, cols, &out, label_cell);
}

extern const char *ble_scalar_face(uint8_t, bool, bool, bool, bool, bool, bool);

static const char *scalar_color(const char *name, uint8_t mode, const char *flags, int batch) {
  const char *value;
  int attrs = 0;
  if (batch && mode != 3 && ordinary_name(name) && absent_global(name, 0)) {
    value = NULL;
  } else if (!strcmp(name, "@") || !strcmp(name, "$")) {
    /* load-user-state receives the variable name and options as arguments,
       so its indirect expansion of @ is always nonempty, as is the PID. */
    value = "1";
  } else if (name[0] >= '1' && name[0] <= '9' && !name[1]) {
    SHELL_VAR *params = var_lookup("_ble_edit_exec_lastparams", shell_variables);
    if (params && !copyable_array(params)) return NULL;
    value = params ? array_reference(array_cell(params), name[0] - '1') : NULL;
  } else {
    if (!strcmp(name, "_") || !strncmp(name, "__ble_", 6) || !strncmp(name, "_ble_local_", 11) ||
        !ordinary_global(name)) return NULL;
    SHELL_VAR *global = var_lookup(name, global_variables);
    attrs = global->attributes;
    if (attrs & ~(att_exported | att_readonly | att_integer)) return NULL;
    value = global->value;
  }
  const char *face = ble_scalar_face(mode, value != NULL, value && *value,
                                     attrs & att_exported, attrs & att_readonly, attrs & att_integer,
                                     strchr(flags, 'u') != NULL);
  SHELL_VAR *attr = face ? var_lookup(face, shell_variables) : NULL;
  long id;
  if (!attr || (attr->attributes & ~(att_local | att_readonly)) || attr->dynamic_value ||
      attr->assign_func || !decimal_offset(attr->value, &id)) return NULL;
  return attr->value;
}

/* A template has checked the stock readers and excluded named loaders.
   Read the live binding at the query, without copying the variable value. */
static int parameter_face(WORD_LIST *args) {
  SHELL_VAR *dst = var_lookup("ret", shell_variables);
  SHELL_VAR *flags = var_lookup("_ble_bash_set", shell_variables);
  if (!args || !args->word || !args->next || !args->next->word || args->next->next ||
      !dst || dst->context != variable_context || !local_p(dst) ||
      (dst->attributes & ~(att_local | att_invisible)) || dst->dynamic_value || dst->assign_func ||
      !flags || (flags->attributes & ~(att_local | att_readonly)) || !flags->value ||
      flags->dynamic_value || flags->assign_func || echo_command_at_execute || function_trace_mode ||
      debugging_mode || mark_modified_vars || unbound_vars_is_error || match_ignore_case ||
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready"))
    return 1;
  const char *name = args->word->word, *mode = args->next->word->word;
  char loader[256] = "ble/variable#load-user-state/variable:";
  if (!*name || *mode < '0' || *mode > '3' || mode[1] ||
      strlen(name) >= sizeof(loader) - strlen(loader) || find_function(strcat(loader, name))) return 1;
  const char *color = scalar_color(name, *mode - '0', flags->value, 0);
  return color && bind_variable_value(dst, (char *)color, 0) ? 0 : 1;
}

extern const char *ble_template_query(const char *, size_t, size_t, size_t *, uint8_t *);

static int word_ifs(WORD_LIST *);

/* Only plan across the stock saved-state readers. Bash still performs
   each lookup in order, including attribute and operator handling. */
static int saved_readers(void) {
  static const char *const readers[] = {"ble/variable#load-user-state/variable:BASH_REMATCH", NULL};
  SHELL_VAR *saved = var_lookup("_ble_bash_BASH_REMATCH", shell_variables);
  return ordinary_rematch() && saved && saved->attributes == att_array && copyable_array(saved) &&
         plain_setting("_ble_bash_BASH_REMATCH_level", "1") &&
         !word_ifs(NULL) && changed_readers_match("_ble_syntax_stock_rematch_loader", readers);
}

/* Validate the entire query list before importing a template. After import,
   paint one contiguous run, stopping before the first Bash-only lookup. */
static int template_queries(WORD_LIST *args) {
  if (!args || !args->word || args->next || echo_command_at_execute || function_trace_mode ||
      debugging_mode || mark_modified_vars || unbound_vars_is_error || match_ignore_case ||
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready") ||
      !plain_setting("_ble_local_mixed_mode", "mixed")) return 1;
  if (!strcmp(args->word->word, "saved")) return !saved_readers();
  int checked_saved = 0;
  int paint = !strcmp(args->word->word, "paint");
  if (!paint && strcmp(args->word->word, "check")) return 1;
  SHELL_VAR *start = var_lookup("i", shell_variables), *size = var_lookup("n", shell_variables);
  SHELL_VAR *list = var_lookup("queries", shell_variables);
  ARRAY *rows = copyable_array(list);
  long i, n;
  if (!local_scalar(start) || !local_scalar(size) || !decimal_offset(start->value, &i) ||
      !decimal_offset(size->value, &n) || !n || n > 262144 || i > INT_MAX - n ||
      !rows || !local_p(list) || list->context != variable_context ||
      array_num_elements(rows) > 2 * n) return 1;

  SHELL_VAR *text = var_lookup("text", shell_variables);
  SHELL_VAR *cursor = var_lookup("_ble_local_query_index", shell_variables);
  SHELL_VAR *attrs = var_lookup("_ble_syntax_attr", shell_variables);
  SHELL_VAR *flags = var_lookup("_ble_bash_set", shell_variables);
  long first = 0;
  if (paint && (!local_scalar(cursor) || cursor->context != variable_context ||
      !decimal_offset(cursor->value, &first) || first >= array_num_elements(rows) ||
      !attrs || attrs->attributes != att_array ||
      !attrs->value || attrs->dynamic_value || attrs->assign_func ||
      !flags || (flags->attributes & ~(att_local | att_readonly)) || !flags->value ||
      flags->dynamic_value || flags->assign_func)) return 1;

  long k;
  for (k = first; k < array_num_elements(rows); ++k) {
    size_t off;
    uint8_t mode;
    const char *row = array_reference(rows, k);
    const char *name = row ? ble_template_query(row, i, i + n, &off, &mode) : NULL;
    char loader[256] = "ble/variable#load-user-state/variable:";
    if (!name || strlen(name) >= sizeof(loader) - strlen(loader)) break;
    if (!strcmp(name, "BASH_REMATCH") || !strcmp(name, "IFS")) {
      if (paint || (!checked_saved && !saved_readers())) break;
      checked_saved = 1;
    } else if (find_function(strcat(loader, name))) break;
    if (!paint) {
      if (!passive_name(name)) break;
      if (mode == 3) {
        if (!local_scalar(text) || locale_mb_cur_max <= 1 || strcmp(nl_langinfo(CODESET), "UTF-8")) break;
        size_t len;
        const char *token = ble_utf8_word(text->value, off, strlen(name), &len);
        if (!token || len != strlen(name) || memcmp(token, name, len)) break;
      }
    } else {
      const char *color = scalar_color(name, mode, flags->value, 1);
      if (!color || array_insert(array_cell(attrs), off, (char *)color) < 0) break;
    }
  }
  if (!paint) return k != array_num_elements(rows);
  if (k == first) return 1;
  char next[32];
  snprintf(next, sizeof(next), "%ld", k);
  return bind_variable_value(cursor, next, 0) ? 0 : 1;
}

static int word_parameter(const char *name) {
  char loader[256] = "ble/variable#load-user-state/variable:";
  return name && ordinary_name(name) && strlen(name) < sizeof(loader) - strlen(loader) &&
         strncmp(name, "__ble_", 6) && strncmp(name, "_ble_local_", 11) &&
         !find_function(strcat(loader, name));
}

static bool passive_operand(const char *name, bool assignment) {
  if (!word_parameter(name)) return false;
  if (assignment) return absent_global(name, 0);
  return !var_lookup(name, shell_variables) || ordinary_global(name);
}

extern bool ble_merge_operands(void *, int64_t, int64_t,
                               const char *(*)(void *, size_t, int64_t),
                               bool (*)(void *, int64_t, const char *),
                               bool (*)(const char *, bool));

static int merge_operands(WORD_LIST *args) {
  SHELL_VAR *groups = var_lookup("groups", shell_variables);
  ARRAY *rows = copyable_array(groups);
  long start;
  if (!args || !args->word || args->next || !decimal_offset(args->word->word, &start) ||
      !rows || groups->context != variable_context || !local_p(groups) ||
      echo_command_at_execute || function_trace_mode || debugging_mode || mark_modified_vars ||
      unbound_vars_is_error || match_ignore_case || !plain_setting("stock_declarations", "1") ||
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready"))
    return 1;
  ARRAY *tables[6] = {rows, NULL, NULL, NULL, NULL, array_create()};
  if (!tables[5]) return 1;
  if (!ble_merge_operands(tables, array_num_elements(rows), start, read_paint_cell, write_paint_cell,
                          passive_operand)) {
    array_dispose(tables[5]);
    return 1;
  }
  install_cells(groups, tables[5]);
  return 0;
}

/* The caller already extracted the names. A loader can be installed
   between two words, so check both functions and bindings on every call. */
static int word_ifs(WORD_LIST *args) {
  static const char *const loaders[] = {
    "ble/util/assign", "ble/function#try", "ble/is-function", "ble/util/setexit",
    "ble/variable#load-user-state/variable:IFS", "ble/base/adjust-bash-options/.load-user-state",
    "ble/variable#get-attr", "ble/variable#print-global-definitions",
    "ble/variable#for-global-variables", NULL
  };
  static const char *const printers[] = {"ble/variable#print-user-definitions", NULL};
  if (echo_command_at_execute || function_trace_mode || debugging_mode || mark_modified_vars ||
#if DEFAULT_COMPAT_LEVEL >= 50
      localvar_inherit ||
#endif
      unbound_vars_is_error || match_ignore_case || !shell_variables || !global_variables ||
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready") ||
      !plain_setting("_ble_bash_IFS", " \t\n") || !plain_setting("IFS", " \t\n") ||
      find_function("declare") || find_function("printf") || find_function("local")) return 1;
  for (; args; args = args->next) {
    const char *name = args->word ? args->word->word : NULL;
    if (!word_parameter(name)) return 1;
    if ((var_lookup(name, shell_variables) || var_lookup(name, global_variables)) && !ordinary_global(name))
      return 1;
  }
  return !(changed_readers_match("_ble_syntax_stock_word_loaders", loaders) &&
           changed_readers_match("_ble_syntax_stock_word_defs", printers));
}

static const char *const hidden_readers[] = {
  "ble/variable#print-global-definitions/.print-decl", "ble/variable#is-global/.test", "ble/util/print", NULL
};

extern bool ble_word_declarations(const char *const *, size_t, unsigned char *, size_t);

/* Only emit unset declarations for hidden, absent globals. Direct scalar
   bindings are read by the original evaluator, including uppercase names. */
static int word_defs(WORD_LIST *args) {
  static const char *const walk[] = {"ble/util/joblist/__suppress__", "ble/set#add", "ble/array#push", NULL};
  SHELL_VAR *dst = var_lookup("__ble_user_vdefs", shell_variables);
  if (!local_scalar(dst) || dst->context != variable_context || *dst->value || word_ifs(NULL)) return 1;
  if (args && !changed_readers_match("_ble_syntax_stock_scope_walk", walk)) return 1;
  const char *hidden[32];
  size_t count = 0;
  for (; args; args = args->next) {
    const char *name = args->word ? args->word->word : NULL;
    char loader[256] = "ble/variable#load-user-state/variable:";
    /* The shell printer introduces these names in its own frame. */
    if (!name || !strcmp(name, "Q") || !strcmp(name, "q") || !strcmp(name, "args") || !strcmp(name, "var"))
      return 1;
    if (*name >= 'A' && *name <= 'Z') {
      if (strlen(name) >= sizeof(loader) - strlen(loader) ||
          strspn(name, "_abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789") != strlen(name) ||
          find_function(strcat(loader, name))) return 1;
    } else if (!word_parameter(name)) return 1;
    SHELL_VAR *global = var_lookup(name, global_variables);
    if (global) {
      if (!ordinary_global(name)) return 1;
    } else if (var_lookup(name, shell_variables)) {
      if (count == sizeof(hidden)/sizeof(*hidden) || !ordinary_name(name) ||
          !absent_global_impl(name, 1, att_array)) return 1;
      hidden[count++] = name;
    }
  }
  if (count && !changed_readers_match("_ble_syntax_stock_hidden_readers", hidden_readers)) return 1;
  unsigned char buf[4096];
  return !(ble_word_declarations(hidden, count, buf, sizeof(buf)) &&
           bind_variable_value(dst, (char *)buf, 0));
}

extern bool ble_quoted_literal(const char *, unsigned char *, size_t);

static int stock_word_eval(void) {
  static const char *const readers[] = {
    "ble/syntax:bash/simple-word/extract-parameter-names",
    "ble/syntax:bash/simple-word/extract-parameter-names/.process-dquot",
    "ble/syntax:bash/simple-word/eval/.eval-set", "ble/syntax:bash/simple-word/eval/.set-result", NULL
  };
  return !word_ifs(NULL) && changed_readers_match("_ble_syntax_stock_word_eval", readers);
}

static int quoted_literal(WORD_LIST *args) {
  SHELL_VAR *src = var_lookup("wtxt", shell_variables);
  SHELL_VAR *dst = var_lookup("_ble_local_literal", shell_variables);
  if (args || !local_scalar(src) || !local_scalar(dst) || dst->context != variable_context ||
      *dst->value || echo_command_at_execute || function_trace_mode || debugging_mode ||
      unbound_vars_is_error || mark_modified_vars || match_ignore_case ||
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready"))
    return 1;
  size_t n = strlen(src->value);
  if (n < 2 || n > 4194304) return 1;
  unsigned char *buf = calloc(n, 1);
  if (!buf) return 1;
  int ok = ble_quoted_literal(src->value, buf, n) && bind_variable_value(dst, (char *)buf, 0);
  free(buf);
  return !ok;
}

extern int32_t ble_word_operand(const char *, unsigned char *, size_t);

static int word_value(WORD_LIST *args) {
  SHELL_VAR *dst = var_lookup("_ble_local_word_value", shell_variables);
  WORD_LIST *mode = args ? args->next : NULL;
  if (mode && (mode->next || !mode->word)) return 1;
  int grouped = mode && !strcmp(mode->word->word, "grouped") && plain_setting("quoted_arguments", "1");
  int list = mode && !strcmp(mode->word->word, "list") && plain_setting("stock_declarations", "1");
  if (mode && !grouped && !list) return 1;
  if (!args || !args->word || !local_scalar(dst) || dst->context != variable_context ||
      *dst->value) return 1;
  unsigned char buf[1024] = {0};
  int kind = ble_word_operand(args->word->word, buf, sizeof(buf));
  if (!kind) return 1;
  char *value = (char *)buf;
  if (kind == 4) {
    /* Never read an uppercase getter or follow an indirect binding.
       Quoted argument groups require an absent name. Assignment lists
       can also use a plain, directly visible scalar. */
    char loader[256] = "ble/variable#load-user-state/variable:";
    if ((!grouped && !list) || !strcmp(value, "Q") || strlen(value) >= sizeof(loader) - strlen(loader) ||
        find_function(strcat(loader, value))) return 1;
    if (var_lookup(value, shell_variables) || var_lookup(value, global_variables)) {
      if (!list || !ordinary_global(value)) return 1;
      SHELL_VAR *global = var_lookup(value, global_variables);
      if ((global->attributes & ~(att_exported | att_readonly)) || !global->value) return 1;
      value = global->value;
    } else {
      value = "";
    }
  } else if (kind == 5) {
    /* Match .eval-set: an absent index zero clears positional arguments. */
    SHELL_VAR *params = var_lookup("_ble_edit_exec_lastparams", shell_variables);
    if (!grouped || !params || !array_p(params) || !passive_name("_ble_edit_exec_lastparams") ||
        !array_cell(params) || array_reference(array_cell(params), 0)) return 1;
    value = "";
  } else if (kind != 1) {
    /* .eval-set itself declares ext. Its binding differs from this frame. */
    if (!word_parameter(value) || !strcmp(value, "ext")) return 1;
    if (absent_global(value, 0)) {
      if (var_lookup(value, shell_variables) &&
          !changed_readers_match("_ble_syntax_stock_hidden_readers", hidden_readers)) return 1;
      value = "";
    } else {
      if (!ordinary_global(value)) return 1;
      SHELL_VAR *global = var_lookup(value, global_variables);
      if ((global->attributes & ~(att_exported | att_readonly)) || !global->value) return 1;
      value = global->value;
    }
    if (kind == 3 && *value) return 1;
  }
  if (!stock_word_eval()) return 1;
  return bind_variable_value(dst, value, 0) ? 0 : 1;
}

/* Recheck every registered entry at each template boundary. A loader can
   redefine a function without changing its name between two frames. */
static int handlers_match(WORD_LIST *args, const char *snapshot) {
  const char *names[256];
  size_t count = 0;
  if (!args || function_trace_mode || debugging_mode || echo_command_at_execute) return 1;
  for (; args; args = args->next) {
    if (!args->word || count >= sizeof(names) / sizeof(*names) - 1) return 1;
    names[count++] = args->word->word;
  }
  names[count] = NULL;
  return !changed_readers_match(snapshot, names);
}

#ifndef BLE_FORWARD_ONLY_ARRAY
extern bool ble_paint_attributes(void *, int64_t, const char *const *, size_t,
                                 const char *(*)(void *, size_t, int64_t),
                                 bool (*)(void *, int64_t, const char *));

static int paint_attributes(WORD_LIST *args) {
  static const char *const readers[] = {"ble/syntax/attr2g", NULL};
  SHELL_VAR *size = var_lookup("len", shell_variables);
  SHELL_VAR *base = var_lookup("g", shell_variables);
  SHELL_VAR *mapping = var_lookup("_ble_syntax_attr2iface", shell_variables);
  SHELL_VAR *faces = var_lookup("_ble_faces", shell_variables);
  SHELL_VAR *dst = var_lookup(paint_arrays[0], shell_variables);
  ARRAY *attrs = copyable_array(var_lookup("_ble_syntax_attr", shell_variables));
  long n;
  if (args || echo_command_at_execute || function_trace_mode || debugging_mode ||
      mark_modified_vars || unbound_vars_is_error || match_ignore_case ||
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready") ||
      !local_scalar(size) || !decimal_offset(size->value, &n) || n < 256 || n > 4194304 ||
      !attrs || array_num_elements(attrs) != n || !local_scalar(base) ||
      !copyable_array(dst) || local_p(dst) || find_function("local") ||
      !changed_readers_match("_ble_syntax_stock_attr2g", readers)) return 1;
  SHELL_VAR *iface = var_lookup("iface", shell_variables);
  if (iface && (readonly_p(iface) || nameref_p(iface) || iface->dynamic_value || iface->assign_func)) return 1;
  if (!mapping || mapping->attributes != att_array || !mapping->value || mapping->dynamic_value || mapping->assign_func ||
      !faces || faces->attributes != att_array || !faces->value || faces->dynamic_value || faces->assign_func ||
      array_max_index(array_cell(mapping)) >= 256) return 1;
  const char *palette[256];
  for (int i = 0; i < 256; ++i) {
    char *id = array_reference(array_cell(mapping), i);
    long index, color;
    palette[i] = base->value;
    if (id) {
      if (!decimal_offset(id, &index) || index > INT_MAX) return 1;
      palette[i] = array_reference(array_cell(faces), index);
    }
    if (!decimal_offset(palette[i], &color)) return 1;
  }
  ARRAY *tables[] = {attrs, NULL, NULL, NULL, NULL, array_create()};
  if (!tables[5]) return 1;
  if (!ble_paint_attributes(tables, n, palette, 256, read_paint_cell, write_paint_cell)) {
    array_dispose(tables[5]);
    return 1;
  }
  install_cells(dst, tables[5]);
  return 0;
}

#endif
static int paint_changed_glyphs(WORD_LIST *args) {
  if (args || echo_command_at_execute || function_trace_mode || debugging_mode || mark_modified_vars ||
      unbound_vars_is_error || match_ignore_case || var_lookup("FUNCNEST", shell_variables) ||
#if DEFAULT_COMPAT_LEVEL >= 50
      localvar_inherit ||
#endif
      !plain_setting("bleopt_native_backend", "auto") || !plain_setting("_ble_syntax_scope_status", "ready") ||
      !plain_setting("_ble_highlight_layer_disabled_prev", "") ||
      !plain_setting("_ble_highlight_layer_overwrite_mode_index", "-1")) return 1;
  ARRAY *changed = copyable_array(var_lookup("_ble_textmap_ichg", shell_variables));
  ARRAY *order = copyable_array(var_lookup("_ble_highlight_layer_list", shell_variables));
  ARRAY *region = copyable_array(var_lookup("_ble_highlight_layer_region_osel", shell_variables));
  if (!changed || array_num_elements(changed) < 48 || !region || array_num_elements(region) || !order) return 1;
  static const char *const layers[] = {"plain", "syntax", "menu_filter", "region", "overwrite_mode", "disabled"};
  long count = array_num_elements(order);
  if (count != 5 && count != 6) return 1;
  for (long i=0; i<count; ++i) {
    const char *name = array_reference(order, i);
    if (!name || strcmp(name, layers[i + (count == 5 && i >= 2)])) return 1;
  }
  static const char *const menu[] = {"ble/highlight/layer:menu_filter/getg", NULL};
  static const char *const syntax[] = {"ble/highlight/layer:syntax/getg", NULL};
  static const char *const sgr[] = {"ble/color/g2sgr", NULL};
  static const char *const readers[] = {"ble/highlight/layer/getg", "ble/highlight/layer/update/getg",
    "ble/highlight/layer:plain/getg", "ble/highlight/layer:region/getg", "ble/highlight/layer:{selection}/getg",
    "ble/highlight/layer:overwrite_mode/getg", "ble/highlight/layer:disabled/getg",
    "ble/util/restore-vars", "ble/is-array", "ble/array#is-sparse", NULL};
  if (!changed_readers_match("_ble_textarea_stock_readers", readers) ||
      !changed_readers_match("_ble_highlight_stock_getg", syntax) ||
      !changed_readers_match("_ble_color_stock_g2sgr", sgr) ||
      (count == 6 && (!plain_setting("_ble_highlight_layer_menu_filter_beg", "") ||
                      !changed_readers_match("_ble_textarea_stock_menu_reader", menu)))) return 1;

  /* These are locals and temporary assignments in the original layer chain.
     A getter, nameref or readonly outer binding requires its actual callback. */
  static const char *const scratch[] = {"LEVEL", "ichg", "g", "ret", "i", "index", "layer_name", "layer_prefix",
    "osel", "olen", "__ble_name", "__ble_prefix", "obeg", "oend", "mid",
    "_ble_highlight_layer_menu_filter_end", "_ble_complete_menu0_end", NULL};
  for (const char *const *name = scratch; *name; ++name) {
    SHELL_VAR *v = var_lookup(*name, shell_variables);
    if (v && (readonly_p(v) || nameref_p(v) || v->dynamic_value || v->assign_func)) return 1;
  }
  static const char *const builtins[] = {"builtin", "local", "set", "return", "shift", "eval", NULL};
  for (const char *const *name = builtins; *name; ++name) {
    struct builtin *b = builtin_address_internal((char *)*name, 0);
    if (find_function(*name) || !b || b->handle) return 1;
  }
  SHELL_VAR *enabled = var_lookup("bleopt_highlight_syntax", shell_variables);
  SHELL_VAR *dst = var_lookup("_ble_textarea_buffer", shell_variables);
  SHELL_VAR *palette = var_lookup("_ble_color_g2sgr", shell_variables);
  SHELL_VAR *source = var_lookup("HIGHLIGHT_BUFF", shell_variables);
  ARRAY *glyph = copyable_array(var_lookup("_ble_textmap_glyph", shell_variables));
  ARRAY *old = copyable_array(dst);
  if (!enabled || !enabled->value || !*enabled->value || !plain_setting("bleopt_highlight_syntax", enabled->value) ||
      !local_scalar(source) || source->context != variable_context || !old || dst->attributes != att_array ||
      !glyph || !palette || palette->attributes != att_array || !palette->value ||
      palette->dynamic_value || palette->assign_func) return 1;
  long n = array_num_elements(glyph);
  if (n < 1024 || n >= INT_MAX || (array_num_elements(old) != n && array_num_elements(old) != n+1)) return 1;
  ARRAY *tables[] = {NULL, NULL, NULL, array_cell(palette), glyph, NULL, changed};
  for (int i=0; i<3; ++i) {
    tables[i] = copyable_array(var_lookup(paint_arrays[i], shell_variables));
    if (!tables[i] || array_num_elements(tables[i]) != n) return 1;
  }
  tables[5] = array_copy(old);
  if (!tables[5]) return 1;
  if (!ble_paint_changed_glyphs(tables, array_num_elements(changed), n, read_paint_cell, write_paint_cell)) {
    array_dispose(tables[5]); return 1;
  }
  install_cells(dst, tables[5]);
  return 0;
}

/* Compose a dense cached range while all five arrays still have their
   checked shape. A failed palette lookup leaves the old buffer intact. */
static int cached_glyphs(ARRAY **layers, long begin, long end) {
  SHELL_VAR *initial = var_lookup("g", shell_variables), *size = var_lookup("iN", shell_variables);
  SHELL_VAR *upper = var_lookup("umax", shell_variables), *previous = var_lookup("gprev", shell_variables);
  SHELL_VAR *dst = var_lookup("_ble_highlight_layer_syntax_buff", shell_variables);
  SHELL_VAR *palette = var_lookup("_ble_color_g2sgr", shell_variables);
  ARRAY *plain = copyable_array(var_lookup("_ble_highlight_layer_plain_buff", shell_variables));
  ARRAY *old = copyable_array(dst);
  long n, last;
  if (!local_scalar(initial) || !local_scalar(size) || !local_scalar(upper) || !local_scalar(previous) ||
      strcmp(initial->value, previous->value) || !decimal_offset(size->value, &n) ||
      !decimal_offset(upper->value, &last) || n >= INT_MAX || last > n || last < begin ||
      end != (last == n ? n : last + 1) || begin > 64 || n-end > 64-begin || !plain || !old ||
      local_p(dst) || array_num_elements(plain) != n || array_num_elements(old) != n+1 ||
      !palette || palette->attributes != att_array || !palette->value || palette->dynamic_value || palette->assign_func) return 1;
  SHELL_VAR *level = var_lookup("_ble_util_assign_level", shell_variables);
  long depth;
  if (!level || level->attributes || !decimal_offset(level->value, &depth) ||
      level->dynamic_value || level->assign_func) return 1;
  /* Unusual caller bindings can make the shell's skipped scratch assignments observable. */
  static const char *const names[] = {"changes", "idx", "line", "ret", "count", "offset", "style", "prev",
                                      "_ble_local_tmpfile", "_ble_local_ret"};
  for (size_t k = 0; k < sizeof(names)/sizeof(*names); ++k) {
    SHELL_VAR *v = var_lookup(names[k], shell_variables);
    if (v && (readonly_p(v) || nameref_p(v) || v->dynamic_value || v->assign_func)) return 1;
  }
  ARRAY *next = array_copy(plain);
  if (!next) return 1;
  for (long j = 0; j <= begin+(n-end); ++j) {
    long i = j < begin ? j : end+(j-begin);
    char *cell = (i == n && last == n) ? "" : array_reference(old, i);
    if (!cell || array_insert(next, i, cell) < 0) goto fail;
  }
  ARRAY *tables[] = {layers[0], layers[1], layers[2], array_cell(palette), plain, next};
  if (!ble_paint_cached_range(tables, begin, end, initial->value, read_paint_cell, write_paint_cell)) goto fail;
  install_cells(dst, next);
  return 0;
fail:
  array_dispose(next);
  return 1;
}

/* Stream the three dense slices without expanding each cell to a shell word.
   Rust still validates the rows and computes their color transitions. */
static int write_color_range(WORD_LIST *args, int paint) {
  /* Read the same dynamic slice and separator as the fallback, without
     invoking a getter or following an arithmetic reference. */
  SHELL_VAR *start = var_lookup("umin", shell_variables), *length = var_lookup("len", shell_variables);
  SHELL_VAR *ifs = var_lookup("IFS", shell_variables);
  int full = args && args->word && !args->next && !strcmp(args->word->word, "full");
  long begin, count;
  if ((args && !full) || !local_scalar(start) || !local_scalar(length) || !local_scalar(ifs) ||
      strcmp(ifs->value, " ") || !decimal_offset(start->value, &begin) ||
      !decimal_offset(length->value, &count) || count < 16384 || count > INT_MAX ||
      begin > INT_MAX - count || (full && begin != 0)) return 1;
  long end = begin + count;
  ARRAY *layers[3];
  for (int k = 0; k < 3; ++k) {
    SHELL_VAR *var = var_lookup(paint_arrays[k], shell_variables);
    if (!var || local_p(var) || !(layers[k] = copyable_array(var)) ||
        array_num_elements(layers[k]) < end || (full && array_num_elements(layers[k]) != end)) return 1;
  }
  if (paint) return cached_glyphs(layers, begin, end);
  for (int k = 0; k < 3; ++k) {
    for (long i = begin; i < end; ++i) {
      const char *value = array_reference(layers[k], i);
      if (i != begin && putchar(' ') == EOF) return 1;
      if (value && *value && fputs(value, stdout) == EOF) return 1;
    }
    if (putchar('\n') == EOF) return 1;
  }
  return fflush(stdout) != 0;
}

/* Ordinary empty cells are already the desired word color. Leave sparse
   arrays, special bindings and unsupported bounds to the shell assignment. */
static int clear_word_colors(WORD_LIST *args) {
  long begin, end;
  if (!args || !args->word || strcmp(args->word->word, "_ble_highlight_layer_syntax2_table")) return 1;
  args = args->next;
  if (!args || !args->word || !args->next || !args->next->word || args->next->next ||
      !decimal_offset(args->word->word, &begin) || !decimal_offset(args->next->word->word, &end) ||
      end > INT_MAX || end < begin || end - begin < 4096) return 1;
  /* The fallback creates a named local index before assigning. Its caller
     may have supplied a readonly binding or a function shadowing local. */
  SHELL_VAR *script = var_lookup("_ble_local_script", shell_variables);
  if (!local_scalar(script) || script->context != variable_context || find_function("local") ||
      var_lookup("i_ble_highlight_layer_syntax2_table", shell_variables)) return 1;
  SHELL_VAR *var = var_lookup("_ble_highlight_layer_syntax2_table", shell_variables);
  if (!var || var->attributes != att_array || !var->value || var->dynamic_value || var->assign_func) return 1;
  ARRAY *table = array_cell(var);
  if (end > array_num_elements(table) || array_max_index(table) != array_num_elements(table) - 1) return 1;
  for (long i = begin; i < end; ++i) {
    const char *cell = array_reference(table, i);
    if (!cell || *cell) array_insert(table, i, "");
  }
  return 0;
}

/* Bash matches the last table itself to retain BASH_REMATCH. Check the other
   three grammars and every count before writing any ordinary indexed array.
   Sparse frames can then keep the empty cells already present in the parser. */
static int import_rows(WORD_LIST *args) {
  static const char *const names[] = {
    "_ble_syntax_stat", "_ble_syntax_tree", "_ble_syntax_attr", "_ble_syntax_nest"
  };
  long offset, count;
  if (!args) return 0; /* Capability query. */
  WORD_LIST *count_arg = args->next;
  if (!args->word || !count_arg || !count_arg->word ||
      !decimal_offset(args->word->word, &offset) || !decimal_offset(count_arg->word->word, &count) ||
      !count || count > 262144 || offset > INT_MAX - count)
    return 1;
  args = count_arg->next;
  SHELL_VAR *payload = var_lookup("payload", shell_variables);
  if (!payload || payload->attributes != (att_array | att_local) || !payload->value ||
      payload->dynamic_value || payload->assign_func)
    return 1;
  ARRAY *tables[4];
  const char *blocks[4];
  size_t capacity = 0;
  for (unsigned t = 0; t < 4; ++t) {
    SHELL_VAR *var = var_lookup(names[t], shell_variables);
    if (!var || var->attributes != att_array || !var->value || var->dynamic_value || var->assign_func)
      return 1;
    tables[t] = array_cell(var);
    blocks[t] = array_reference(array_cell(payload), t);
    if (!blocks[t]) return 1;
    const char *p = blocks[t], *end;
    long cells = 0;
    while ((end = strchr(p, '~'))) {
      if ((size_t)(end - p) > capacity) capacity = end - p;
      ++cells;
      p = end + 1;
    }
    if (*p || cells != count) return 1;
    if (t < 3) {
      regex_t regex;
      if (!args || !args->word || regcomp(&regex, args->word->word, REG_EXTENDED | REG_NOSUB)) return 1;
      int rc = regexec(&regex, blocks[t], 0, NULL, 0);
      regfree(&regex);
      if (rc) return 1;
      args = args->next;
    }
  }
  if (args) return 1;
  char *row = malloc(capacity + 1);
  if (!row) return 1;
  for (unsigned t = 0; t < 4; ++t) {
    const char *cell = blocks[t];
    for (long pos = offset; pos < offset + count; ++pos) {
      const char *end = strchr(cell, '~');
      size_t len = end - cell;
      const char *old = array_reference(tables[t], pos);
      if (!old || strlen(old) != len || memcmp(old, cell, len)) {
        memcpy(row, cell, len);
        row[len] = 0;
        array_insert(tables[t], pos, row);
      }
      cell = end + 1;
    }
  }
  free(row);
  return 0;
}
#endif

static int visible_global(WORD_LIST *args) {
  static int signals[4];
  static int initialized;
  if (!args || !args->word || temporary_env) return 1;
  if (!initialized) {
    signals[0] = decode_signal("DEBUG", 0);
    signals[1] = decode_signal("RETURN", 0);
    signals[2] = decode_signal("CHLD", 0);
    signals[3] = decode_signal("ERR", 0);
    initialized = 1;
  }
  /* The original scope probe forks. A user trap can observe the probe or
     its child's exit and change the variable before the actual read. */
  for (unsigned i = 0; i < sizeof(signals) / sizeof(signals[0]); ++i)
    if (signals[i] < 0 || signal_is_trapped(signals[i])) return 1;

#ifdef BLE_SCOPE_TEXT
#ifdef BLE_SCOPE_ARRAYS
  if (!strcmp(args->word->word, "--template-queries")) return template_queries(args->next);
  if (!strcmp(args->word->word, "--parameter-face")) return parameter_face(args->next);
  if (!strcmp(args->word->word, "--quoted-literal")) return quoted_literal(args->next);
  if (!strcmp(args->word->word, "--word-value")) return word_value(args->next);
  if (!strcmp(args->word->word, "--word-defs")) return word_defs(args->next);
  if (!strcmp(args->word->word, "--word-ifs")) return word_ifs(args->next);
  if (!strcmp(args->word->word, "--paint-group")) return paint_group(args->next);
  if (!strcmp(args->word->word, "--word-colors")) return word_colors(args->next);
  if (!strcmp(args->word->word, "--label")) return trace_label(args->next);
  if (!strcmp(args->word->word, "--simple-batch")) return simple_batch(args->next);
  if (!strcmp(args->word->word, "--unpack-paste")) return unpack_paste(args->next);
  if (!strcmp(args->word->word, "--read-paste")) return read_paste(args->next);
  if (!strcmp(args->word->word, "--merge-operands")) return merge_operands(args->next);
  if (!strcmp(args->word->word, "--literal-groups")) return literal_groups(args->next);
  if (!strcmp(args->word->word, "--word-plan")) return word_plan(args->next);
  if (!strcmp(args->word->word, "--tree-links")) return tree_links(args->next);
  if (!strcmp(args->word->word, "--plan-handlers")) return handlers_match(args->next, "_ble_syntax_plan_handler_defs");
  if (!strcmp(args->word->word, "--local-shadow")) {
    WORD_LIST *arg = args->next;
    const char *name = arg && arg->word ? arg->word->word : NULL;
    /* A plain function local can be shadowed again by is-global/.test.
       Keep the subshell for custom probes, traps and unusual scopes. */
    return !name || arg->next || !ordinary_name(name) || !absent_global(name, 1) ||
           function_trace_mode || debugging_mode || echo_command_at_execute ||
#if DEFAULT_COMPAT_LEVEL >= 50
           localvar_inherit ||
#endif
           find_function("local") ||
           !changed_readers_match("_ble_syntax_stock_hidden_readers", hidden_readers);
  }
  if (!strcmp(args->word->word, "--literal-readers"))
    return !stock_word_eval() || handlers_match(args->next, "_ble_syntax_declaration_defs");
  if (!strcmp(args->word->word, "--confirm-prefix")) return confirm_prefix(args->next);
  if (!strcmp(args->word->word, "--pack-files")) return pack_files(args->next);
  if (!strcmp(args->word->word, "--layout-frame")) return layout_frame(args->next);
  if (!strcmp(args->word->word, "--prepare-layout-tail")) return prepare_layout_tail(args->next);
  if (!strcmp(args->word->word, "--shift-layout-rows")) return shift_layout_rows(args->next);
  if (!strcmp(args->word->word, "--quoted-word-match")) return word_match(args->next, 0);
  if (!strcmp(args->word->word, "--word-match")) return word_match(args->next, 1);
  if (!strcmp(args->word->word, "--skip-empty-parse-cells")) return skip_empty_parse_cells(args->next);
  if (!strcmp(args->word->word, "--save-parse-tail")) return save_parse_tail(args->next);
  if (!strcmp(args->word->word, "--copy-cells")) return copy_cells(args->next);
  if (!strcmp(args->word->word, "--dense-color-buffers")) return dense_color_buffers(args->next);
  if (!strcmp(args->word->word, "--paint-changed-glyphs")) return paint_changed_glyphs(args->next);
  /* Older shells may share a single lookup cursor across arrays. */
#ifndef BLE_FORWARD_ONLY_ARRAY
  if (!strcmp(args->word->word, "--paint-attributes")) return paint_attributes(args->next);
  if (!strcmp(args->word->word, "--color-transitions")) return full_frame(args->next, 0);
  if (!strcmp(args->word->word, "--paint-styles")) return full_frame(args->next, 1);
#endif
  if (!strcmp(args->word->word, "--paint-cached")) return args->next ? 1 : write_color_range(NULL, 1);
  if (!strcmp(args->word->word, "--write-color-range")) return write_color_range(args->next, 0);
  if (!strcmp(args->word->word, "--clear-word-colors")) return clear_word_colors(args->next);
  if (!strcmp(args->word->word, "--splice-cells")) return splice_cells(args->next);
  if (!strcmp(args->word->word, "--import-rows")) return import_rows(args->next);
#endif
  if (!strcmp(args->word->word, "--same-source-word")) return same_source_word(args->next);
  if (!strcmp(args->word->word, "--word-slice")) return word_slice(args->next);
  if (!strcmp(args->word->word, "--parse-slice")) return parse_slice(args->next);
  if (!strcmp(args->word->word, "--parse-tail")) return parse_tail(args->next);
#endif
  if (!strcmp(args->word->word, "--function-prefix"))
    return args->next && args->next->word && !args->next->next
      ? list_functions(args->next->word->word) : 1;
  if (!strcmp(args->word->word, "--passive-reads")) return !passive_reads(args->next);
  int missing = !strcmp(args->word->word, "--hidden-unset");
  int absent = !strcmp(args->word->word, "--absent-global");
  if (missing || absent) args = args->next;
  if (!args || !args->word || args->next || !ordinary_name(args->word->word)) return 1;
  return !((missing || absent) ? absent_global(args->word->word, missing) : ordinary_global(args->word->word));
}

static char *doc[] = {"Succeed when NAME is a directly visible, ordinary global binding.",
                      "--hidden-unset succeeds for an absent global hidden by ordinary locals.",
                      "--absent-global also accepts missing names with no local shadows.",
                      "--passive-reads accepts parameter names with no dynamic or indirect bindings.",
                      "--function-prefix prints matching visible functions as sorted NUL records.",
#ifdef BLE_SCOPE_TEXT
                      "--parse-slice delimiter|word|operand|completed reads live parser characters into a local.",
                      "--parse-tail OFFSET copies the UTF-8 parser suffix into its local tail when supported.",
                      "--same-source-word checks the live source, bounds and word before local inheritance.",
                      "--word-slice bounds|node copies a UTF-8 word for the active syntax highlighter.",
#endif
#ifdef BLE_SCOPE_ARRAYS
                      "--local-shadow confirms a plain local with no global for the stock scope probe.",
                      "--literal-readers verifies stock expansion and highlighting functions.",
                      "--plan-handlers verifies the live parser functions against their saved definitions.",
                      "--confirm-prefix PREFIX checks every live completion insertion.",
                      "--pack-files packs live UTF-8 file completion rows into empty local arrays.",
                      "--layout-frame stages positions, glyphs, plain text and changed cells for a full paste.",
                      "--prepare-layout-tail saves positions and shifts the cached positions and glyphs after an edit.",
                      "--shift-layout-rows translates a dense suffix of canonical screen positions.",
                      "--copy-cells SRC DST [SIZE [MAX_OLD_SIZE | BEGIN END COUNT]] copies dense indexed cells.",
                      "--template-queries saved|check|paint checks saved readers, validates a frame or colors its next scalar run.",
                      "--parameter-face NAME MODE selects a live scalar color for a template.",
                      "--quoted-literal decodes a complete literal double-quoted word.",
                      "--word-value WORD [grouped|list] resolves a literal or ordinary parameter for the highlighter.",
                      "--word-defs [NAME ...] prepares default IFS and hidden unset declarations.",
                      "--word-ifs accepts words needing only the default IFS declaration.",
                      "--paint-group ENDS COLOR or --paint-group ENDS \"KIND WIDTH\" quoted paints a literal group.",
                      "--word-colors FIRST LAST BEGIN END paints syntax words in the second color layer.",
                      "--label stages plain text and palette lookups for a short ASCII label.",
                      "--simple-batch parses an initial literal command span into blank syntax tables.",
                      "--unpack-paste extracts a complete text packet and its replay header.",
                      "--read-paste [codes] reads a terminal packet with a replayable byte backup.",
                      "--merge-operands START groups passive conditions and absent assignment references.",
                      "--literal-groups MODE CMD ARG COND FUNC VAL VAR ARGV PAT FOR1 FOR2 CASE2 groups literal words.",
                      "--word-plan KIND [ARG ARGV ARGE VAR] stages indexed words or command records.",
                      "--tree-links indexes syntax nodes and forward sibling links in a local array.",
                      "--dense-color-buffers checks all five dense arrays used for cached painting.",
                      "--word-match path|separated|simple WORD|noglob WORD|expanded WORD reuses compiled stock expressions during highlighting.",
                      "--quoted-word-match path|simple WORD|noglob WORD matches standard EREs on long literals.",
                      "--skip-empty-parse-cells skips empty parser rows before the next live callback.",
                      "--save-parse-tail saves the unchanged suffix of the parser tables.",
                      "--write-color-range [full] streams a range or three complete color tables to Rust.",
#ifndef BLE_FORWARD_ONLY_ARRAY
                      "--paint-attributes expands the live syntax palette into the first color layer.",
                      "--color-transitions collects full-frame style changes from the live layers.",
                      "--paint-styles applies a resolved style palette to the full plain frame.",
#endif
                      "--paint-cached composes a dense range of glyphs using cached SGR sequences.",
                      "--paint-changed-glyphs applies cached styles to changed display glyphs.",
                      "--clear-word-colors ARRAY BEGIN END fills a dense range with the default word color.",
                      "--splice-cells BEGIN OLD_END NEW_END ARRAY [LENGTH] shifts a dense editor array near its end.",
                      "Use suffix for OLD_END to refill from the corresponding prototype positions.",
                      "--import-rows verifies and installs large syntax parser tables.",
#endif
                      0};
/* The loader requests a symbol tagged with the digest of its own executable. */
struct builtin BLE_SCOPE_STRUCT = {
  "ble/builtin/visible-global", visible_global, BUILTIN_ENABLED, doc,
  "ble/builtin/visible-global [--hidden-unset|--absent-global] NAME | --passive-reads [NAME ...] | --function-prefix PREFIX"
#ifdef BLE_SCOPE_TEXT
  " | --parse-slice delimiter|word|operand|completed | --parse-tail OFFSET|resumed | --parse-slice reference|operator | --same-source-word | --word-slice bounds|node"
#endif
#ifdef BLE_SCOPE_ARRAYS
  " | --copy-cells SRC DST [SIZE [MAX_OLD_SIZE | BEGIN END COUNT]] | --template-queries saved|check|paint | --parameter-face NAME MODE | --quoted-literal | --word-value WORD [grouped|list] | --word-defs [NAME ...] | --word-ifs [NAME ...] | --label | --simple-batch SIZE CTX ARGS | --unpack-paste | --read-paste [codes] | --merge-operands START | --literal-groups MODE CMD ARG COND FUNC VAL VAR ARGV PAT FOR1 FOR2 CASE2 | --word-plan KIND [ARG ARGV ARGE VAR] | --tree-links | --paint-group ENDS COLOR [quoted] | --word-colors FIRST LAST BEGIN END | --word-match path|separated|simple WORD|noglob WORD|expanded WORD | --quoted-word-match path|simple WORD|noglob WORD"
  " | --local-shadow NAME | --literal-readers NAME ... | --plan-handlers NAME ... | --confirm-prefix PREFIX | --pack-files | --layout-frame ARGS | --prepare-layout-tail | --shift-layout-rows | --skip-empty-parse-cells | --save-parse-tail"
  " | --dense-color-buffers | --write-color-range [full]"
#ifndef BLE_FORWARD_ONLY_ARRAY
  " | --paint-attributes | --color-transitions | --paint-styles"
#endif
  " | --paint-cached | --paint-changed-glyphs"
  " | --clear-word-colors ARRAY BEGIN END | --splice-cells BEGIN OLD_END NEW_END ARRAY [LENGTH]"
  " | --import-rows [OFFSET COUNT REGEX REGEX REGEX]"
#endif
  , 0
};
