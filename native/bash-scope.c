/* Read-only adapter to the variable table owned by the running Bash. */
#include "config.h"
#include "builtins.h"
#include "variables.h"
#include <string.h>

/* These Bash functions are exported by shells with loadable builtins.
   Some distributions omit trap.h from their loadable development headers. */
extern int decode_signal(char *, int);
extern int signal_is_trapped(int);

static int ordinary_global(const char *name) {
  /* Leave Bash's special names and parameters to its normal scope probe. */
  if (!(*name == '_' || (*name >= 'a' && *name <= 'z')) ||
      strspn(name, "_abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789") != strlen(name) ||
      !strcmp(name, "_") || !strcmp(name, "histchars") || !strcmp(name, "ignoreeof"))
    return 0;

  /* var_lookup neither follows namerefs nor invokes dynamic variable
     getters. Even find_global_variable_noref would run a getter here. */
  SHELL_VAR *global = var_lookup(name, global_variables);
  return global && global->context == 0 && !global->dynamic_value && !global->assign_func &&
         !nameref_p(global) && !specialvar_p(global) && !invisible_p(global) &&
         global == var_lookup(name, shell_variables);
}

static int visible_global(WORD_LIST *args) {
  static int signals[4];
  static int initialized;
  if (!args || !args->word || args->next || temporary_env) return 1;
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

  return !ordinary_global(args->word->word);
}

static char *doc[] = {"Succeed when NAME is a directly visible, ordinary global binding.", 0};
/* The loader requests a symbol tagged with the digest of its own executable. */
struct builtin BLE_SCOPE_STRUCT = {
  "ble/builtin/visible-global", visible_global, BUILTIN_ENABLED, doc,
  "ble/builtin/visible-global NAME", 0
};
