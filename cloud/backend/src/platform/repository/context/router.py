from __future__ import annotations

from fastapi import APIRouter, Depends, Request, Response, status

from src.common_schemas import ApiResponse
from src.config import settings
from src.platform.identity.auth.dependencies import get_current_user
from src.platform.identity.auth.models import CurrentUser
from src.platform.identity.authorization.dependencies import AuthorizedProject, require_project_action
from src.shared_types.grants import ProjectAction
from src.platform.idempotency import mark_idempotency_replay, require_idempotency_key
from src.platform.repository.context.dependencies import get_repository_context_service
from src.platform.repository.context.schemas import (
    GitCredentialIssueRequest,
    GitCredentialOut,
    GitCredentialRevocationOut,
    GitRemoteOut,
    RepositoryContextResolveRequest,
    RepositoryProjectContextOut,
    RepositoryProjectSummaryOut,
)
from src.platform.repository.context.service import RepositoryContextService
from src.shared_types.repository_target import repository_target_scope_id
from src.platform.repository.target.protocol import require_repository_target_contract
from src.platform.repository.target.schemas import repository_target_schema
from src.platform.access.adapters.git.locator import canonical_git_url
from src.platform.repository.hosting.dependencies import require_git_hosting

context_router = APIRouter(
    tags=["repository-context"],
    dependencies=[Depends(require_repository_target_contract)],
)


issuance_router = APIRouter(
    tags=["repository-context"],
    dependencies=[Depends(require_repository_target_contract)],
)


def _cloud_origin(request: Request) -> str:
    return settings.PUBLIC_URL or f"{request.url.scheme}://{request.url.netloc}"


@issuance_router.post(
    "/projects/{project_id}/git-credentials",
    dependencies=[Depends(require_git_hosting)],
    response_model=ApiResponse[GitCredentialOut],
    status_code=status.HTTP_201_CREATED,
)
def issue_git_credential(
    payload: GitCredentialIssueRequest,
    request: Request,
    response: Response,
    idempotency_key: str = Depends(require_idempotency_key),
    authorized: AuthorizedProject = Depends(require_project_action(ProjectAction.CONTENT_READ)),
    current_user: CurrentUser = Depends(get_current_user),
    service: RepositoryContextService = Depends(get_repository_context_service),
):
    issued = service.issue_git_credential(
        authorized.project.id,
        current_user.user_id,
        idempotency_key,
        payload.target,
        payload.mode,
        payload.credential,
    )
    response.status_code = status.HTTP_200_OK if issued.replayed else status.HTTP_201_CREATED
    mark_idempotency_replay(response, replayed=issued.replayed)
    target = repository_target_schema(issued.target)
    return ApiResponse.success(
        data=GitCredentialOut(
            id=issued.credential_id,
            mode=issued.mode,
            remote=GitRemoteOut(
                url=canonical_git_url(
                    _cloud_origin(request),
                    issued.target.project_id,
                    repository_target_scope_id(issued.target),
                ),
                target=target,
            ),
        ),
        message="Git credential issued",
    )


@context_router.delete(
    "/projects/{project_id}/git-credentials/{credential_id}",
    response_model=ApiResponse[GitCredentialRevocationOut],
)
def revoke_git_credential(
    project_id: str,
    credential_id: str,
    current_user: CurrentUser = Depends(get_current_user),
    service: RepositoryContextService = Depends(get_repository_context_service),
):
    service.revoke_git_credential(
        project_id,
        current_user.user_id,
        credential_id,
    )
    return ApiResponse.success(
        data=GitCredentialRevocationOut(id=credential_id),
        message="Git credential revoked",
    )


@context_router.post(
    "/projects/{project_id}/repository-context",
    response_model=ApiResponse[RepositoryProjectContextOut],
)
def get_repository_context(
    payload: RepositoryContextResolveRequest,
    authorized: AuthorizedProject = Depends(require_project_action(ProjectAction.PROJECT_READ)),
    current_user: CurrentUser = Depends(get_current_user),
    service: RepositoryContextService = Depends(get_repository_context_service),
):
    context = service.get_repository_context(
        authorized.project.id,
        current_user.user_id,
        payload.target,
    )
    project = context.project
    return ApiResponse.success(
        data=RepositoryProjectContextOut(
            target=repository_target_schema(context.target),
            project=RepositoryProjectSummaryOut(
                id=project.id,
                name=project.name,
                description=project.description,
                org_id=project.org_id,
                visibility=project.visibility,
                bound_git_branch=project.bound_git_branch,
                updated_at=project.updated_at.isoformat() if project.updated_at else None,
                **context.grant.as_api_fields(),
            ),
            scope_path=context.scope_path,
        )
    )


def build_router(*, hosting: bool) -> APIRouter:
    routes = APIRouter()
    if hosting:
        routes.include_router(issuance_router)
    # Existing credentials remain revocable while public Git is disabled.
    routes.include_router(context_router)
    return routes


router = build_router(hosting=settings.GIT_HOSTING_ENABLED)
