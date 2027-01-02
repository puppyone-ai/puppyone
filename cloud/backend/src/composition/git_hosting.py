"""Install the public Git surface only. RunGitTransport does not use these routes."""

from fastapi import Depends, FastAPI

from src.platform.repository.hosting.service import RepositoryServices


def install_git_hosting(app: FastAPI, repository: RepositoryServices) -> None:
    if not repository.hosting:
        return

    from src.platform.access.adapters.git.hosting.operations import operations_router
    from src.platform.access.adapters.git.hosting.project_view import router as project_view
    from src.platform.access.adapters.git.hosting.request_lease import git_project_write_lease
    from src.platform.access.adapters.git.hosting.router import router as protocol_router
    from src.platform.access.identity_router import router as identity_router

    app.include_router(project_view, prefix="/api/v1", tags=["projects"])
    app.include_router(
        protocol_router,
        tags=["git-protocol"],
        dependencies=[Depends(git_project_write_lease)],
    )
    # Metadata handlers check Runtime grants without acquiring a mutating lease.
    app.include_router(operations_router, prefix="/git", tags=["git-protocol"])
    app.include_router(identity_router, prefix="/api/v1", tags=["repo-identity"])
