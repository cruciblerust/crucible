<?php

declare(strict_types=1);

namespace Crucible2\Runner\PHPStan\Rules;

use PhpParser\Node;
use PHPStan\Analyser\Scope;
use PHPStan\Node\CollectedDataNode;
use PHPStan\Rules\IdentifierRuleError;
use PHPStan\Rules\Rule;
use PHPStan\Rules\RuleErrorBuilder;
use Crucible2\Runner\PHPStan\Collectors\CrucibleDataCollector;
use Crucible2\Runner\PHPStan\Coverage\CoverageSource;
use Crucible2\Runner\PHPStan\Coverage\ObservedTypes;
use Crucible2\Runner\PHPStan\Coverage\Status;

use function array_key_first;
use function is_file;
use function rtrim;
use function sprintf;

/**
 * A data source a rule reads that cannot vouch for anything, said once per
 * analysis instead of leaving its rule silent: missing, unreadable, or
 * coverage older than the files it describes. Only a source turned off, by
 * `path: null` or by `auto` in a project without Crucible files, is silent.
 *
 * @implements Rule<CollectedDataNode>
 */
final readonly class CrucibleDataRule implements Rule
{
    public function __construct(
        private CoverageSource $coverage,
        private ObservedTypes $observed,
    ) {}

    public function getNodeType(): string
    {
        return CollectedDataNode::class;
    }

    /**
     * @return list<IdentifierRuleError>
     */
    public function processNode(Node $node, Scope $scope): array
    {
        if ($node->get(CrucibleDataCollector::class) === []) {
            return [];
        }

        $errors   = [];
        $composer = rtrim($this->coverage->root, '/\\') . '/composer.json';
        $fallback = is_file($composer) ? $composer : array_key_first($node->get(CrucibleDataCollector::class));

        foreach ([
            [$this->coverage->file, $this->coverage->status(), 'coverage', 'cargo-crucible --coverage', 'crucibleCoverage'],
            [$this->observed->file, $this->observed->status(), 'observed types', 'cargo-crucible --observe-types', 'crucibleObservedTypes'],
        ] as [$file, $status, $what, $command, $parameter]) {
            if ($file === null || $status === Status::Off || $status === Status::Ready) {
                continue;
            }

            $errors[] = $status === Status::Missing
                ? RuleErrorBuilder::message(sprintf('No %s at %s, so the rule that reads it judges nothing.', $what, $file))
                    ->identifier('crucible.dataMissing')
                    ->tip(sprintf('Run %s, or set %s.path: null to turn the rule off.', $command, $parameter))
                    ->file($fallback)
                    ->line(1)
                    ->build()
                : RuleErrorBuilder::message(sprintf('%s is not %s this version of Crucible reads: unreadable, or a format version it does not know.', $file, $what))
                    ->identifier('crucible.dataUnreadable')
                    ->tip(sprintf('Run %s again.', $command))
                    ->file($file)
                    ->line(1)
                    ->build();
        }

        $stale = $this->coverage->staleFiles();

        if ($this->coverage->file !== null && $stale > 0) {
            $errors[] = RuleErrorBuilder::message(sprintf(
                '%d file%s changed since the coverage at %s was written, so %s methods are not judged.',
                $stale,
                $stale === 1 ? '' : 's',
                $this->coverage->file,
                $stale === 1 ? 'its' : 'their',
            ))
                ->identifier('crucible.coverageStale')
                ->tip('Run the coverage again.')
                ->file($this->coverage->file)
                ->line(1)
                ->build();
        }

        return $errors;
    }
}
