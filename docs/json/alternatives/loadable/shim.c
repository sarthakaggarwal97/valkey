/* Entry point of the loadable build: the server looks up ValkeyModule_OnLoad in a shared object. */
struct ValkeyModuleCtx;
struct ValkeyModuleString;
int ValkeyModule_OnLoad_json(struct ValkeyModuleCtx *ctx, struct ValkeyModuleString **argv, int argc);
__attribute__((visibility("default"))) int ValkeyModule_OnLoad(struct ValkeyModuleCtx *ctx, struct ValkeyModuleString **argv, int argc) {
    return ValkeyModule_OnLoad_json(ctx, argv, argc);
}
