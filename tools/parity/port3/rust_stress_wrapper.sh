#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# Run official JSC stress commands under the Rust shell.
# JSC-only baseline options are dropped; test-specific unknown options fail
# closed as unsupported engine options and are logged for classification.
set -u
log=${RUST_STRESS_OPTIONS_LOG:-/dev/null}
rust=${RUST_STRESS_SHELL:?set RUST_STRESS_SHELL}
unsupported=""
keep=""
file=""
for arg in "$@"; do
    case $arg in
        --validateOptions=*|--validateExceptionChecks=*|--useFunctionDotArguments=*|\
        --useFTLJIT=*|--useDollarVM=*|--maxPerThreadStackUsage=*)
            ;;
        --useConcurrentJIT=*|--thresholdForJITAfterWarmUp=*|--scribbleFreeCells=*|\
        --validateGraph=*|--validateBytecode=*|--validateBCE=*|--useSamplingProfiler=*|\
        --forceUnlinkedDFG=*|--allowNonSPTagging=*|--useAsyncStackTrace=*|\
        --useExplicitResourceManagement=*|--useArchitectureSpecificOptimizations=*)
            unsupported="$unsupported $arg"
            ;;
        --*)
            unsupported="$unsupported $arg"
            ;;
        *)
            keep="$keep\n$arg"
            case $arg in *.js) file=$arg ;; esac
            ;;
    esac
done
if [ -n "$unsupported" ]; then
    printf 'UNSUPPORTED\t%s\t%s\t%s\n' "$PWD" "$file" "$unsupported" >>"$log"
    exit 125
fi
# Execute with the remaining non-option arguments.
set -- $(printf "$keep")
exec "$rust" "$@"
