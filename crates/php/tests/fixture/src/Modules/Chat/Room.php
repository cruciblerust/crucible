<?php

declare(strict_types=1);

namespace Fixture\Modules\Chat;

// A method named like the module's Topic is no use of it.
interface Room
{
    public function Topic(int $Topic): void;
}
