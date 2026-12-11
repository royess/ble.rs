/* Adapter to ordinary variables and functions owned by the running Bash. */
#include "config.h"
#include "builtins.h"
#include "variables.h"
#include <string.h>
#include <stdio.h>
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

/* The parser repeatedly takes ${text:i} before dispatching a token to
   Bash. Borrow its source directly and write only its ordinary local tail. */
static int parse_tail(WORD_LIST *args) {
  if (!args || !args->word || args->next || locale_mb_cur_max <= 1 ||
      strcmp(nl_langinfo(CODESET), "UTF-8")) return 1;
  const char *number = args->word->word;
  if (!*number || (*number == '0' && number[1]) ||
      strspn(number, "0123456789") != strlen(number)) return 1;
  errno = 0;
  long offset = strtol(number, NULL, 10);
  if (errno == ERANGE) return 1;

  SHELL_VAR *src = var_lookup("text", shell_variables), *dst = var_lookup("tail", shell_variables);
  if (!src || src->attributes != att_local || !src->value || src->dynamic_value || src->assign_func ||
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
                      "--parse-tail OFFSET copies the UTF-8 parser suffix into its local tail when supported.", 0};
/* The loader requests a symbol tagged with the digest of its own executable. */
struct builtin BLE_SCOPE_STRUCT = {
  "ble/builtin/visible-global", visible_global, BUILTIN_ENABLED, doc,
  "ble/builtin/visible-global [--hidden-unset] NAME | --passive-reads [NAME ...] | --function-prefix PREFIX | --parse-tail OFFSET", 0
};
