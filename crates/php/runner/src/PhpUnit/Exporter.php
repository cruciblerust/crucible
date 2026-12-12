<?php

declare(strict_types=1);

namespace Crucible2\Runner\PhpUnit;

use Crucible2\Runner\Export;

/**
 * Answers `SebastianBergmann\Exporter\Exporter`: a value as a failure shows
 * it, which Laravel's ArraySubset writes into its description. The text is
 * crucible's own, the one Export writes everywhere else.
 */
final class Exporter
{
    public function export(mixed $value, int $indentation = 0): string
    {
        return Export::value($value);
    }
}
