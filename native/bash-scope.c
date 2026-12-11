/* Adapter to ordinary variables and functions owned by the running Bash. */
#include "config.h"
#include "builtins.h"
#include "variables.h"
#include <string.h>
#include <stdio.h>
#include <limits.h>
#include <regex.h>
#include <stdlib.h>
#include <errno.h>

/* These Bash functions are exported by shells with loadable builtins.
   Some distributions omit trap.h from their loadable development headers. */
extern int decode_signal(char *, int);
extern int signal_is_trapped(int);

#if defined(BLE_RUST_TEXT) && defined(HANDLE_MULTIBYTE)
#include <langinfo.h>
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

/* The parser repeatedly takes ${text:i} before dispatching a token to
   Bash. Borrow its source directly and write only its ordinary local tail. */
static int parse_tail(WORD_LIST *args) {
  if (!args || !args->word || args->next || locale_mb_cur_max <= 1 ||
      strcmp(nl_langinfo(CODESET), "UTF-8")) return 1;
  long offset;
  if (!decimal_offset(args->word->word, &offset)) return 1;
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
static int hidden_unset(const char *name) {
  if (var_lookup(name, global_variables)) return 0;
  unsigned shadows = 0;
  VAR_CONTEXT *scope = shell_variables;
  for (; scope && scope != global_variables; scope = scope->down) {
    BUCKET_CONTENTS *entry = scope->table ? hash_search(name, scope->table, 0) : 0;
    if (!entry) continue;
    SHELL_VAR *var = entry->data;
    if (!vc_isfuncenv(scope) || !var || !local_p(var) || var->context != scope->scope ||
        var->dynamic_value || var->assign_func ||
        (var->attributes & ~(att_local | att_invisible)) || ++shadows >= 20)
      return 0;
  }
  return scope == global_variables && shadows > 0;
}

/* Classification may inspect both the visible value and a hidden global.
   A lookup with a user-supplied getter or a nameref must run in its actual
   parser frame. Inspect binding descriptors without evaluating their values. */
static int passive_reads(WORD_LIST *names) {
  if (!shell_variables || !global_variables) return 0;
  for (; names; names = names->next) {
    if (!names->word) return 0;
    const char *name = names->word->word;
    if (name[0] && !name[1] && strchr("0123456789@*#?$!-", name[0])) continue;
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
    if (!global_seen) return 0;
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

#if defined(BLE_RUST_TEXT) && defined(HANDLE_MULTIBYTE) && (OPTIMIZE_SEQUENTIAL_ARRAY_ASSIGNMENT || defined(ALT_ARRAY_IMPLEMENTATION))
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

#if defined(BLE_RUST_TEXT) && defined(HANDLE_MULTIBYTE)
#if OPTIMIZE_SEQUENTIAL_ARRAY_ASSIGNMENT || defined(ALT_ARRAY_IMPLEMENTATION)
  if (!strcmp(args->word->word, "--clear-word-colors")) return clear_word_colors(args->next);
  if (!strcmp(args->word->word, "--splice-cells")) return splice_cells(args->next);
  if (!strcmp(args->word->word, "--import-rows")) return import_rows(args->next);
#endif
  if (!strcmp(args->word->word, "--word-slice")) return word_slice(args->next);
  if (!strcmp(args->word->word, "--parse-tail")) return parse_tail(args->next);
#endif
  if (!strcmp(args->word->word, "--function-prefix"))
    return args->next && args->next->word && !args->next->next
      ? list_functions(args->next->word->word) : 1;
  if (!strcmp(args->word->word, "--passive-reads")) return !passive_reads(args->next);
  int missing = !strcmp(args->word->word, "--hidden-unset");
  if (missing) args = args->next;
  if (!args || !args->word || args->next || !ordinary_name(args->word->word)) return 1;
  return !(missing ? hidden_unset(args->word->word) : ordinary_global(args->word->word));
}

static char *doc[] = {"Succeed when NAME is a directly visible, ordinary global binding.",
                      "--hidden-unset succeeds for an absent global hidden by ordinary locals.",
                      "--passive-reads accepts parameter names with no dynamic or indirect bindings.",
                      "--function-prefix prints matching visible functions as sorted NUL records.",
                      "--word-slice bounds|node copies a UTF-8 word for the active syntax highlighter.",
                      "--clear-word-colors ARRAY BEGIN END fills a dense range with the default word color.",
                      "--splice-cells BEGIN OLD_END NEW_END ARRAY [LENGTH] shifts a dense editor array near its end.",
                      "Use suffix for OLD_END to refill from the corresponding prototype positions.",
                      "--import-rows verifies and installs large syntax parser tables.",
                      "--parse-tail OFFSET copies the UTF-8 parser suffix into its local tail when supported.", 0};
/* The loader requests a symbol tagged with the digest of its own executable. */
struct builtin BLE_SCOPE_STRUCT = {
  "ble/builtin/visible-global", visible_global, BUILTIN_ENABLED, doc,
  "ble/builtin/visible-global [--hidden-unset] NAME | --passive-reads [NAME ...] | --function-prefix PREFIX | --parse-tail OFFSET | --word-slice bounds|node | --clear-word-colors ARRAY BEGIN END | --splice-cells BEGIN OLD_END NEW_END ARRAY [LENGTH] | --import-rows [OFFSET COUNT REGEX REGEX REGEX]", 0
};
