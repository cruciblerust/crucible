<?php

declare(strict_types=1);

namespace Crucible2\Runner;

/**
 * One uses() or pest() call: the test case class and traits it names, the
 * groups it adds, and the directories ->in() gives it. Without ->in(), it
 * covers what declared it: the test file, or a scope file's directory.
 */
final class UsesCall
{
    /** @var list<string>|null directories, relative to the declaring file's directory */
    public ?array $in = null;

    /** @var list<string> */
    public array $groups = [];

    /** @param list<string> $classes */
    public function __construct(public readonly array $classes) {}

    public function in(string ...$directories): self
    {
        $this->in = array_values($directories);

        return $this;
    }

    public function group(string ...$groups): self
    {
        array_push($this->groups, ...$groups);

        return $this;
    }
}
