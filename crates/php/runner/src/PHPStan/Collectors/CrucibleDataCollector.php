<?php

declare(strict_types=1);

namespace Crucible2\Runner\PHPStan\Collectors;

use PhpParser\Node;
use PHPStan\Analyser\Scope;
use PHPStan\Collectors\Collector;
use PHPStan\Node\FileNode;
use Crucible2\Runner\PHPStan\Coverage\CoverageSource;
use Crucible2\Runner\PHPStan\Coverage\ObservedTypes;
use Crucible2\Runner\PHPStan\Coverage\Status;

/**
 * Marks each analysed file while a data source needs saying something about,
 * so CrucibleDataRule runs: PHPStan hands a rule the collected data only
 * when some collector collected something, and the sources' states are not
 * any file's. Each file also depends on the data files, so a source written,
 * changed or removed re-runs the analysis rather than replaying it.
 *
 * @implements Collector<FileNode, true>
 */
final readonly class CrucibleDataCollector implements Collector
{
    public function __construct(
        private CoverageSource $coverage,
        private ObservedTypes $observed,
    ) {}

    public function getNodeType(): string
    {
        return FileNode::class;
    }

    public function processNode(Node $node, Scope $scope): ?bool
    {
        $pending = false;

        foreach ([[$this->coverage->file, $this->coverage->status()], [$this->observed->file, $this->observed->status()]] as [$file, $status]) {
            if ($file === null) {
                continue;
            }

            $scope->trackFileDependency($file);
            $pending = $pending || ($status !== Status::Off && $status !== Status::Ready);
        }

        return $pending || $this->coverage->staleFiles() > 0 ? true : null;
    }
}
